import { bytesToBase64 } from './bytes';
import {
  emptyChatState,
  prependHistory,
  reduceChatEvent,
  stateFromHistory,
  ChatState,
  QueuedMessage,
} from './chatDomain';
import { AbortedError, HarnessError, friendlyError } from './errors';
import { HarnessClient } from './harnessClient';
import {
  bool,
  JsonObject,
  parseJsonObject,
  str,
  strOrNull,
} from './json';
import {
  ChatEvent,
  historyFromJson,
  HistoryPayload,
  parseChatEvent,
  parseNodeMeta,
} from './models';
import { NodeSession } from './session';
import { Store } from './store';

export interface ChatControllerDeps {
  currentSession: () => NodeSession | null;
  isSessionCurrent: (session: NodeSession) => boolean;
  onAuthFailure: (session: NodeSession, error: HarnessError) => void;
  onNotification: (kind: string, harnessId: string, eventId: string) => void;
  getBusySendPolicy: () => Promise<'queue' | 'now'>;
  now?: () => number;
  maxDraftAttachments?: number;
  newId?: () => string;
}

interface BufferedState {
  generation: number;
  buffering: boolean;
  historyLoaded: boolean;
  buffer: ChatEvent[];
  initialLoadStarted: boolean;
  reconnectCalibrating: boolean;
}

/**
 * App-scoped chat controller: one SSE subscription per committed node session
 * generation, history/initial snapshot merge, local queue, single-shot writes
 * and approval/question/plan-review actions. Ported from ChatController.kt.
 */
export class ChatController {
  readonly store = new Store<ChatState>(emptyChatState(0));
  private readonly deps: ChatControllerDeps;
  private subscription: { cancel: () => void } | null = null;
  private stateMeta: BufferedState = {
    generation: -1,
    buffering: false,
    historyLoaded: false,
    buffer: [],
    initialLoadStarted: false,
    reconnectCalibrating: false,
  };
  private session: NodeSession | null = null;
  private submitInFlight = false;
  private actionInFlight = new Set<string>();
  private streamEpoch = 0;
  private notificationHandler: (event: ChatEvent, session: NodeSession) => void = () => undefined;

  constructor(deps: ChatControllerDeps) {
    this.deps = deps;
  }

  private now(): number {
    return (this.deps.now ?? Date.now)();
  }

  private id(): string {
    return this.deps.newId
      ? this.deps.newId()
      : `local-${this.now()}-${Math.random().toString(36).slice(2, 10)}`;
  }

  /** Node settings/meta changed after this controller started (e.g. codeCollapsed). */
  setNotificationHandler(handler: (event: ChatEvent, session: NodeSession) => void) {
    this.notificationHandler = handler;
  }

  private isActive(session: NodeSession): boolean {
    return (
      this.session === session &&
      this.deps.isSessionCurrent(session) &&
      this.store.getSnapshot().streamGeneration === session.ref.generation
    );
  }

  private publish(next: ChatState) {
    this.store.setState(next);
  }

  private update(transform: (prev: ChatState) => ChatState) {
    this.store.update(transform);
  }

  /** Called on committed node switch/disconnect/auth loss. Clears old drafts and queues. */
  handleSessionReset(session: NodeSession | null) {
    this.cancelSubscription();
    this.session = session;
    this.submitInFlight = false;
    this.actionInFlight.clear();
    this.streamEpoch += 1;
    if (!session) {
      this.stateMeta = {
        generation: -1,
        buffering: false,
        historyLoaded: false,
        buffer: [],
        initialLoadStarted: false,
        reconnectCalibrating: false,
      };
      this.publish(emptyChatState(0));
      return;
    }
    this.stateMeta = {
      generation: session.ref.generation,
      buffering: false,
      historyLoaded: false,
      buffer: [],
      initialLoadStarted: false,
      reconnectCalibrating: false,
    };
    this.publish({
      ...emptyChatState(session.ref.generation),
      loadingHistory: true,
      streamStatus: 'connecting',
    });
    this.startStream(session);
  }

  /** Refresh the transcript for the same committed session (foreground sync). */
  refreshSameSession() {
    const session = this.session;
    if (!session || !this.isActive(session)) return;
    void this.reloadHistory(session, true);
  }

  private cancelSubscription() {
    if (this.subscription) {
      this.subscription.cancel();
      this.subscription = null;
    }
  }

  private startStream(session: NodeSession) {
    const generation = session.ref.generation;
    const epoch = ++this.streamEpoch;
    this.subscription = session.client.subscribeEvents({
      onStatus: status => {
        if (epoch !== this.streamEpoch || !this.isActive(session)) return;
        if (status === 'unauthorized') {
          this.deps.onAuthFailure(
            session,
            new HarnessError('节点会话认证已失效', {
              status: 401,
              code: 'unauthorized',
              source: 'NODE',
              phase: 'SSE',
            }),
          );
          return;
        }
        if (status === 'forbidden') {
          this.update(prev => ({ ...prev, streamStatus: 'forbidden' }));
          return;
        }
        this.update(prev => ({ ...prev, streamStatus: status }));
        if (
          status === 'open' &&
          !this.stateMeta.historyLoaded &&
          !this.stateMeta.buffering &&
          !this.stateMeta.initialLoadStarted
        ) {
          this.stateMeta.buffering = true;
          this.stateMeta.initialLoadStarted = true;
          this.stateMeta.buffer = [];
          void this.loadInitialHistory(session, epoch);
        }
      },
      onReconnected: async () => {
        if (epoch !== this.streamEpoch || !this.isActive(session)) return;
        await this.reloadHistory(session, false);
      },
      onEvent: event => this.handleEvent(session, event, epoch),
    });
  }

  private async loadInitialHistory(session: NodeSession, epoch: number) {
    try {
      const payload = await this.fetchHistory(session, null);
      if (epoch !== this.streamEpoch || !this.isActive(session)) return;
      if (payload) {
        const preserved = this.store.getSnapshot();
        const fresh = stateFromHistory(payload, session.ref.generation);
        this.publish({
          ...fresh,
          draft: preserved.draft,
          draftAttachments: preserved.draftAttachments,
          submitting: preserved.submitting,
          submitError: null,
          queued: preserved.queued,
          busy: false,
          streamStatus: preserved.streamStatus,
          loadingHistory: false,
          historyError: null,
        });
        this.stateMeta.historyLoaded = true;
        this.flushBuffer(session, epoch);
      } else {
        this.update(prev => ({
          ...prev,
          loadingHistory: false,
          historyError: '历史响应为空',
        }));
        this.stateMeta.historyLoaded = true;
        this.flushBuffer(session, epoch);
      }
    } catch (error) {
      if (epoch !== this.streamEpoch || !this.isActive(session)) return;
      if (error instanceof HarnessError && error.isNodeAuthRejected) {
        this.deps.onAuthFailure(session, error);
        return;
      }
      this.update(prev => ({
        ...prev,
        loadingHistory: false,
        historyError: friendlyError(error, (key, vars) =>
          key === 'common.notFound' ? '历史加载失败' : key,
        ),
      }));
      this.stateMeta.historyLoaded = true;
      this.flushBuffer(session, epoch);
    }
  }

  private flushBuffer(session: NodeSession, epoch: number) {
    if (epoch !== this.streamEpoch || !this.isActive(session)) return;
    const buffered = [...this.stateMeta.buffer];
    this.stateMeta.buffer = [];
    this.stateMeta.buffering = false;
    for (const event of buffered) {
      if (epoch !== this.streamEpoch || !this.isActive(session)) return;
      this.applyEvent(session, event);
    }
  }

  private async fetchHistory(
    session: NodeSession,
    beforeSeq: number | null,
  ): Promise<HistoryPayload | null> {
    const path = beforeSeq != null ? `/api/history?beforeSeq=${beforeSeq}` : '/api/history';
    const payload = await session.client.getJson(path);
    if (!payload) return null;
    const validated = validateHistoryPayload(payload);
    return historyFromJson(validated);
  }

  private async reloadHistory(session: NodeSession, forceRefresh: boolean) {
    const epoch = this.streamEpoch;
    if (!forceRefresh) {
      this.stateMeta.buffering = true;
      this.stateMeta.buffer = [];
    }
    try {
      const payload = await this.fetchHistory(session, null);
      if (epoch !== this.streamEpoch || !this.isActive(session)) return;
      if (!payload) return;
      const preserved = this.store.getSnapshot();
      const fresh = stateFromHistory(payload, session.ref.generation);
      this.publish({
        ...fresh,
        draft: preserved.draft,
        draftAttachments: preserved.draftAttachments,
        submitting: preserved.submitting,
        submitError: preserved.submitError,
        queued: preserved.queued,
        busy: preserved.busy,
        streamStatus: forceRefresh ? preserved.streamStatus : 'open',
        loadingHistory: false,
        historyError: null,
      });
      this.stateMeta.historyLoaded = true;
      if (!forceRefresh) {
        const buffered = [...this.stateMeta.buffer];
        this.stateMeta.buffer = [];
        this.stateMeta.buffering = false;
        for (const event of buffered) {
          if (session.ref.generation !== this.session?.ref.generation) return;
          this.applyEvent(session, event);
        }
      }
    } catch (error) {
      if (epoch !== this.streamEpoch || !this.isActive(session)) return;
      if (!forceRefresh) {
        this.stateMeta.buffering = false;
        this.stateMeta.buffer = [];
      }
      if (error instanceof HarnessError && error.isNodeAuthRejected) {
        this.deps.onAuthFailure(session, error);
      }
    }
  }

  private handleEvent(session: NodeSession, event: ChatEvent, epoch: number) {
    if (epoch !== this.streamEpoch || !this.isActive(session)) return;
    if (this.stateMeta.buffering) {
      this.stateMeta.buffer.push(event);
      return;
    }
    this.applyEvent(session, event);
  }

  private applyEvent(session: NodeSession, event: ChatEvent) {
    if (this.stateMeta.generation !== session.ref.generation) return;
    // Live events from other control domains (e.g. app-open) are emitted to
    // subscribers but do not mutate the chat transcript.
    if (
      [
        'app-open',
        'app-close',
        'settings-changed',
        'appearance-changed',
        'meta-changed',
      ].includes(event.type)
    ) {
      this.notificationHandler(event, session);
      return;
    }
    this.publish(reduceChatEvent(this.store.getSnapshot(), event, this.now()));
    if (event.type === 'done' || event.type === 'schedule-trigger' || event.type === 'approval-ask') {
      const key = (() => {
        const explicit =
          typeof event.raw.event_id === 'string' ? event.raw.event_id : null;
        if (explicit) return explicit;
        if (event.type === 'done') {
          return `done:${event.turn ?? ''}:${String(event.raw.duration_ms ?? '')}`;
        }
        if (event.type === 'schedule-trigger') {
          return `schedule:${event.schedule?.id ?? ''}:${String(event.occurrenceAt ?? '')}`;
        }
        return `approval:${event.requestId}`;
      })();
      const kind =
        event.type === 'done'
          ? 'chat_done'
          : event.type === 'schedule-trigger'
            ? 'schedule_reminder'
            : 'approval_ask';
      this.deps.onNotification(kind, session.ref.harnessId, key);
    }
    this.notificationHandler(event, session);
    if (event.type === 'done') {
      const state = this.store.getSnapshot();
      if (state.queued.length > 0 && !state.submitting) {
        const [next, ...rest] = state.queued;
        this.update(prev => ({ ...prev, queued: rest }));
        void this.sendQueued(session, next);
      }
    }
  }

  // ------------------------------------------------------------ UI actions

  updateDraft(text: string) {
    this.update(prev => ({ ...prev, draft: text, submitError: null }));
  }

  addAttachment(attachment: {
    name: string;
    bytes: Uint8Array;
    mime: string | null;
    uri: string | null;
    size: number;
  }) {
    const max = this.deps.maxDraftAttachments ?? 8;
    this.update(prev => {
      if (prev.draftAttachments.length >= max) {
        return { ...prev, submitError: `最多添加 ${max} 个附件` };
      }
      return {
        ...prev,
        draftAttachments: [...prev.draftAttachments, attachment],
        submitError: null,
      };
    });
  }

  removeAttachment(index: number) {
    this.update(prev => {
      if (index < 0 || index >= prev.draftAttachments.length) return prev;
      const list = [...prev.draftAttachments];
      list.splice(index, 1);
      return { ...prev, draftAttachments: list };
    });
  }

  removeQueued(id: string) {
    this.update(prev => ({ ...prev, queued: prev.queued.filter(q => q.id !== id) }));
  }

  clearSubmitError() {
    this.update(prev => ({ ...prev, submitError: null }));
  }

  setNotice(text: string | null) {
    this.update(prev => ({ ...prev, notice: text }));
  }

  updateStreamStatus(status: string) {
    this.update(prev => ({ ...prev, streamStatus: status }));
  }

  /** Returns false when nothing was sent or the controller has no active session. */
  async sendCurrentDraft(now = false): Promise<boolean> {
    const session = this.session;
    if (!session || !this.isActive(session)) return false;
    const state = this.store.getSnapshot();
    if (state.submitting || this.submitInFlight) return false;
    const text = state.draft.trim();
    const files = state.draftAttachments;
    if (!text && files.length === 0) return false;
    const plan = state.planModeActive;
    if (state.busy) {
      const policy = await this.deps.getBusySendPolicy();
      if (policy !== 'now') {
        const queued: QueuedMessage = {
          id: this.id(),
          text,
          attachments: files,
          plan,
        };
        this.update(prev => ({
          ...prev,
          queued: [...prev.queued, queued],
          draft: '',
          draftAttachments: [],
          submitError: null,
        }));
        return true;
      }
      this.update(prev => ({ ...prev, draft: '', draftAttachments: [], submitError: null }));
      await this.sendInternal(session, text, files, plan, true, false);
      return true;
    }
    this.update(prev => ({ ...prev, draft: '', draftAttachments: [], submitError: null }));
    await this.sendInternal(session, text, files, plan, false, now);
    return true;
  }

  private async sendQueued(session: NodeSession, message: QueuedMessage) {
    if (!this.isActive(session)) return;
    await this.sendInternal(session, message.text, message.attachments, message.plan, false, false);
  }

  private async sendInternal(
    session: NodeSession,
    text: string,
    files: ChatState['draftAttachments'],
    plan: boolean,
    steer: boolean,
    now: boolean,
  ) {
    if (!this.isActive(session) || this.submitInFlight) return;
    this.submitInFlight = true;
    this.update(prev => ({ ...prev, submitting: true, submitError: null }));
    const optimisticId = this.id();
    this.update(prev => ({
      ...prev,
      entries: [
        ...prev.entries,
        {
          kind: 'user',
          id: optimisticId,
          text,
          timestamp: this.now(),
          attachments: files.map(file => ({
            name: file.name,
            path: '',
            size: file.size,
            previewUrl: null,
          })),
          reminder: null,
          plan,
          serverId: null,
        },
      ],
    }));
    try {
      const payload: JsonObject = {
        text,
        attachments: files.map(file => ({
          name: file.name,
          data: bytesToBase64(file.bytes),
        })),
        mentions: [],
        plan,
      };
      if (!steer) payload.now = now;
      const result = await session.client.postJson(
        steer ? '/api/steer' : '/api/chat',
        payload,
      );
      if (result && result.ok === false) {
        throw new HarnessError(str(result, 'error', '发送失败'), {
          code: 'send_failed',
          source: 'NODE',
        });
      }
      if (!this.isActive(session)) return;
      this.update(prev => ({ ...prev, submitting: false }));
    } catch (error) {
      if (error instanceof HarnessError && error.isNodeAuthRejected && this.isActive(session)) {
        this.deps.onAuthFailure(session, error);
      }
      this.restoreFailedSend(session, optimisticId, text, files, error);
    } finally {
      this.submitInFlight = false;
    }
  }

  private restoreFailedSend(
    session: NodeSession,
    optimisticId: string,
    text: string,
    files: ChatState['draftAttachments'],
    error: unknown,
  ) {
    if (!this.isActive(session)) return;
    this.update(prev => ({
      ...prev,
      entries: prev.entries.filter(entry => entry.id !== optimisticId),
      submitting: false,
      submitError: friendlyError(error, key =>
        key === 'common.networkError' ? '无法连接节点' : key,
      ),
      draft: prev.draft ? prev.draft : text,
      draftAttachments: prev.draftAttachments.length ? prev.draftAttachments : files,
    }));
  }

  async abort() {
    return this.runAction('abort', async session => {
      await session.client.postJson('/api/abort', {});
      this.update(prev => ({ ...prev, notice: '已请求停止' }));
    });
  }

  async compact() {
    return this.runAction('compact', async session => {
      const result = await session.client.postJson('/api/compact', {});
      if (result && result.ok === false) {
        throw new HarnessError(str(result, 'error', '压缩失败'), {
          code: 'compact_failed',
        });
      }
    });
  }

  async setMode(active: boolean) {
    return this.runAction('mode', async session => {
      this.update(prev => ({ ...prev, planModePending: true }));
      const result = await session.client.postJson('/api/mode', { active });
      if (result) {
        this.update(prev => ({
          ...prev,
          planModeActive: bool(result, 'active', active),
          planModePending: bool(result, 'pending', false),
        }));
      } else {
        this.update(prev => ({ ...prev, planModePending: false }));
      }
    });
  }

  async answerApproval(requestId: string, allowed: boolean, always = false) {
    try {
      await this.runAction(`approval:${requestId}`, async session => {
        await session.client.postJson('/api/approval', {
          requestId,
          allowed,
          always,
        });
      });
      return true;
    } catch {
      return false;
    }
  }

  async answerQuestion(
    requestId: string,
    answers: Array<{ id: string; selected: string[] }>,
  ) {
    try {
      await this.runAction(`question:${requestId}`, async session => {
        await session.client.postJson('/api/question', {
          requestId,
          answers: answers.map(answer => ({
            id: answer.id,
            selected: answer.selected,
          })),
        });
      });
      return true;
    } catch {
      return false;
    }
  }

  async cancelQuestion(requestId: string) {
    try {
      await this.runAction(`question:${requestId}`, async session => {
        await session.client.postJson('/api/question', {
          requestId,
          cancelled: true,
        });
      });
      return true;
    } catch {
      return false;
    }
  }

  async answerPlanReview(requestId: string, approved: boolean, feedback?: string | null) {
    try {
      await this.runAction(`plan:${requestId}`, async session => {
        const body: JsonObject = { requestId, approved };
        if (feedback && feedback.trim()) body.feedback = feedback.trim();
        await session.client.postJson('/api/plan-review', body);
      });
      return true;
    } catch {
      return false;
    }
  }

  async loadOlder() {
    const session = this.session;
    if (!session || !this.isActive(session)) return;
    const state = this.store.getSnapshot();
    if (state.loadingOlder || !state.hasMore || state.beforeSeq == null) return;
    const before = state.beforeSeq;
    const generation = session.ref.generation;
    this.update(prev => ({ ...prev, loadingOlder: true, historyError: null }));
    try {
      const payload = await this.fetchHistory(session, before);
      if (
        !this.isActive(session) ||
        this.store.getSnapshot().streamGeneration !== generation
      ) {
        return;
      }
      if (payload) {
        this.update(prev => prependHistory(prev, payload));
      } else {
        this.update(prev => ({
          ...prev,
          loadingOlder: false,
          historyError: '历史响应为空',
        }));
      }
    } catch (error) {
      if (error instanceof HarnessError && error.isNodeAuthRejected) {
        if (this.isActive(session)) this.deps.onAuthFailure(session, error);
        return;
      }
      if (this.isActive(session)) {
        this.update(prev => ({
          ...prev,
          loadingOlder: false,
          historyError: friendlyError(error, key =>
            key === 'common.networkError' ? '无法连接节点' : key,
          ),
        }));
      }
    }
  }

  retryHistory() {
    const session = this.session;
    if (!session || !this.isActive(session)) return;
    this.stateMeta.buffering = true;
    this.stateMeta.buffer = [];
    this.stateMeta.historyLoaded = false;
    this.stateMeta.initialLoadStarted = true;
    this.update(prev => ({
      ...prev,
      loadingHistory: true,
      historyError: null,
      streamStatus: 'connecting',
    }));
    void this.loadInitialHistory(session, this.streamEpoch);
  }

  private async runAction(
    key: string,
    block: (session: NodeSession) => Promise<void>,
  ): Promise<void> {
    const session = this.session;
    if (!session || !this.isActive(session)) {
      throw new HarnessError('尚未连接节点', { code: 'not_connected', source: 'CLIENT' });
    }
    if (this.actionInFlight.has(key)) {
      throw new HarnessError('请求正在处理中', { code: 'action_in_flight', source: 'CLIENT' });
    }
    this.actionInFlight.add(key);
    try {
      await block(session);
      if (!this.isActive(session)) return;
      // Remove handled approval/question/plan only after confirmed success.
      if (key.startsWith('approval:')) {
        const requestId = key.slice('approval:'.length);
        this.update(prev => ({
          ...prev,
          approvals: prev.approvals.filter(a => a.requestId !== requestId),
        }));
      } else if (key.startsWith('question:')) {
        const requestId = key.slice('question:'.length);
        this.update(prev => ({
          ...prev,
          questions: prev.questions.filter(q => q.requestId !== requestId),
        }));
      } else if (key.startsWith('plan:')) {
        const requestId = key.slice('plan:'.length);
        this.update(prev => ({
          ...prev,
          planReviews: prev.planReviews.filter(r => r.requestId !== requestId),
        }));
      }
    } catch (error) {
      if (error instanceof HarnessError && error.isNodeAuthRejected) {
        if (this.isActive(session)) this.deps.onAuthFailure(session, error);
        throw error;
      }
      if (error instanceof AbortedError) throw error;
      if (this.isActive(session)) {
        this.update(prev => ({
          ...prev,
          submitError: friendlyError(error, k =>
            k === 'common.networkError' ? '无法连接节点' : k,
          ),
          planModePending: key === 'mode' ? false : prev.planModePending,
        }));
      }
      throw error;
    } finally {
      this.actionInFlight.delete(key);
    }
  }

  /** Parse an SSE data frame from tests or replay fixtures. */
  static parseEventFromData(data: string): ChatEvent | null {
    const raw = parseJsonObject(data);
    return raw ? parseChatEvent(raw) : null;
  }

  /** Restore session metadata after a node settings update if needed. */
  applyMetaSnapshot(raw: JsonObject) {
    try {
      const meta = parseNodeMeta(raw);
      if (this.session && meta.harnessId === this.session.meta.harnessId) {
        this.session.meta = meta;
      }
    } catch {
      // ignore malformed meta
    }
  }

  get activeSession(): NodeSession | null {
    return this.session;
  }

  dispose() {
    this.cancelSubscription();
    this.session = null;
    this.store.setState(emptyChatState(0));
  }
}

function validateHistoryPayload(payload: JsonObject): JsonObject {
  const messages = payload.messages;
  if (messages !== undefined && !Array.isArray(messages)) {
    throw new HarnessError('历史消息格式无效', { code: 'invalid_history' });
  }
  const schedules = payload.schedules;
  if (schedules !== undefined && !Array.isArray(schedules)) {
    throw new HarnessError('历史计划格式无效', { code: 'invalid_history' });
  }
  if (payload.beforeSeq !== undefined && payload.beforeSeq !== null && typeof payload.beforeSeq !== 'number') {
    throw new HarnessError('历史游标格式无效', { code: 'invalid_history' });
  }
  return payload;
}

export { strOrNull, HarnessClient };
