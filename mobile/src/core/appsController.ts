import {
  AppFailure,
  AppKeys,
  AppsParser,
  AppsRepository,
  AppLaunchPolicy,
  AppLaunchExchange,
} from './apps';
import { HarnessError } from './errors';
import { ChatEvent } from './models';
import { NodeSession } from './session';
import { Store } from './store';
import { shouldRegisterTasksBridge } from './tasksBridge';

export interface AppViewHost {
  destroyCurrentView(): Promise<void>;
  clearWebStorage(origin: string | null): Promise<void>;
  writeCookies(contextUrl: string, setCookies: string[]): Promise<boolean>;
}

export interface AppsListState {
  loading: boolean;
  loaded: boolean;
  apps: ReturnType<typeof AppsParser.parseList>['apps'];
  diagnostics: ReturnType<typeof AppsParser.parseList>['diagnostics'];
  error: string | null;
  busyKey: string | null;
  actionError: string | null;
  notice: string | null;
}

export type AppViewerState =
  | { kind: 'closed' }
  | { kind: 'opening'; appKey: string; appName: string | null; openId: number }
  | {
      kind: 'showing';
      appKey: string;
      appName: string;
      openId: number;
      generation: number;
      origin: string;
      entry: { relativeUrl: string; pathPrefix: string; pathSegments: string[] };
      builtin: boolean;
      registerTasksBridge: boolean;
    }
  | {
      kind: 'failed';
      appKey: string | null;
      appName: string | null;
      message: string;
      openId: number;
      retryable: boolean;
    }
  | { kind: 'closing'; appKey: string; appName: string | null; openId: number };

export interface AppsControllerDeps {
  currentSession: () => NodeSession | null;
  isSessionCurrent: (session: NodeSession) => boolean;
  repository: AppsRepository;
  host: AppViewHost;
  onAuthFailure: (session: NodeSession, error: HarnessError) => void;
  closeTimeoutMs?: number;
  nowMs?: () => number;
  onOpenRequested?: (appKey: string) => void;
}

type OpenSource = 'manual' | 'worker';

type OpenMode =
  | { kind: 'manual'; key: string }
  | { kind: 'worker-record'; key: string; record: NonNullable<ReturnType<typeof AppsParser.parseOpenRecord>> }
  | { kind: 'worker-key'; key: string };

function listInitial(): AppsListState {
  return {
    loading: false,
    loaded: false,
    apps: [],
    diagnostics: [],
    error: null,
    busyKey: null,
    actionError: null,
    notice: null,
  };
}

function withTimeout<T>(promise: Promise<T>, ms: number): Promise<T | null> {
  return new Promise(resolve => {
    let done = false;
    const timer = setTimeout(() => {
      if (!done) {
        done = true;
        resolve(null);
      }
    }, ms);
    promise
      .then(value => {
        if (done) return;
        done = true;
        clearTimeout(timer);
        resolve(value);
      })
      .catch(() => {
        if (done) return;
        done = true;
        clearTimeout(timer);
        resolve(null);
      });
  });
}

/**
 * Single active app WebView state machine. Serializes open/close, fences
 * callbacks by node generation + openId, cleans cookies/site data before and
 * after every view, and consumes only worker `app-open` events.
 */
export class AppsController {
  readonly list = new Store<AppsListState>(listInitial());
  readonly viewer = new Store<AppViewerState>({ kind: 'closed' });
  private readonly deps: AppsControllerDeps;
  private openCounter = 0;
  private listSeq = 0;
  private operationChain: Promise<void> = Promise.resolve();
  private activeKey: string | null = null;
  private activeSession: NodeSession | null = null;
  private displayedKey: string | null = null;
  private displayedSession: NodeSession | null = null;
  private activeSource: OpenSource = 'manual';
  private uiVisible = false;
  private pendingWorker: { generation: number; key: string } | null = null;
  private seenWorkerEvents = new Set<string>();
  private disposed = false;

  constructor(deps: AppsControllerDeps) {
    this.deps = deps;
  }

  private now(): number {
    return (this.deps.nowMs ?? Date.now)();
  }

  private enqueue(task: () => Promise<void>): void {
    this.operationChain = this.operationChain.then(task, task).catch(() => undefined);
  }

  private isCurrentGen(generation: number): boolean {
    const session = this.deps.currentSession();
    return Boolean(
      session &&
        session.ref.generation === generation &&
        this.deps.isSessionCurrent(session),
    );
  }

  private isCurrentOpen(generation: number, openId: number): boolean {
    if (!this.isCurrentGen(generation)) return false;
    const state = this.viewer.getSnapshot();
    return state.kind === 'opening' && state.openId === openId;
  }

  clearActionError() {
    this.list.update(prev => ({ ...prev, actionError: null }));
  }

  dismissNotice() {
    this.list.update(prev => ({ ...prev, notice: null }));
  }

  refreshList() {
    const session = this.deps.currentSession();
    if (!session || this.disposed) return;
    const generation = session.ref.generation;
    const seq = ++this.listSeq;
    this.list.update(prev => ({ ...prev, loading: true, error: null }));
    void (async () => {
      try {
        const payload = await this.deps.repository.listApps(session);
        if (!this.isCurrentGen(generation) || seq !== this.listSeq) return;
        this.list.update(prev => ({
          ...prev,
          loading: false,
          loaded: true,
          apps: payload.apps,
          diagnostics: payload.diagnostics,
          error: null,
        }));
      } catch (error) {
        if (!this.isCurrentGen(generation) || seq !== this.listSeq) return;
        if (error instanceof HarnessError && error.isNodeAuthRejected) {
          this.deps.onAuthFailure(session, error);
          return;
        }
        this.list.update(prev => ({
          ...prev,
          loading: false,
          error: friendlyAppMessage(error),
        }));
      }
    })();
  }

  async toggleApp(key: string): Promise<void> {
    const session = this.deps.currentSession();
    if (!session) return;
    if (this.list.getSnapshot().busyKey != null) return;
    const generation = session.ref.generation;
    const summary = this.list.getSnapshot().apps.find(app => app.key === key);
    const stopping = summary?.status === 'running';
    this.list.update(prev => ({ ...prev, busyKey: key, actionError: null }));
    try {
      if (stopping) {
        const shownKey = this.viewer.getSnapshot().kind !== 'closed'
          ? (this.viewer.getSnapshot() as { appKey?: string | null }).appKey ?? null
          : null;
        if (shownKey === key) {
          await this.closeViewInternal(true, false);
        }
      }
      if (stopping) await this.deps.repository.stopApp(session, key);
      else await this.deps.repository.startApp(session, key);
      if (!this.isCurrentGen(generation)) return;
      this.list.update(prev => ({
        ...prev,
        busyKey: prev.busyKey === key ? null : prev.busyKey,
      }));
      this.refreshList();
    } catch (error) {
      if (!this.isCurrentGen(generation)) return;
      if (error instanceof HarnessError && error.isNodeAuthRejected) {
        this.deps.onAuthFailure(session, error);
        return;
      }
      this.list.update(prev => ({
        ...prev,
        busyKey: prev.busyKey === key ? null : prev.busyKey,
        actionError: friendlyAppMessage(error),
      }));
    }
  }

  openApp(key: string) {
    if (!AppKeys.parse(key)) return;
    const session = this.deps.currentSession();
    if (!session) return;
    const state = this.viewer.getSnapshot();
    if (
      state.kind === 'showing' &&
      state.appKey === key &&
      state.generation === session.ref.generation
    ) {
      return;
    }
    if (state.kind === 'opening' && state.appKey === key) return;
    this.deps.onOpenRequested?.(key);
    this.beginOpen(session, { kind: 'manual', key }, 'manual');
  }

  refreshActiveApp() {
    const state = this.viewer.getSnapshot();
    const key =
      state.kind === 'showing' || state.kind === 'failed' ? state.appKey : null;
    if (!key) return;
    const session = this.activeSession;
    if (!session || !this.deps.isSessionCurrent(session)) return;
    this.beginOpen(session, { kind: 'manual', key }, this.activeSource);
  }

  retryFailed() {
    const state = this.viewer.getSnapshot();
    if (state.kind !== 'failed' || !state.appKey) return;
    const session = this.activeSession ?? this.deps.currentSession();
    if (!session || !this.deps.isSessionCurrent(session)) return;
    this.beginOpen(session, { kind: 'manual', key: state.appKey }, this.activeSource);
  }

  /** Close only releases this device view; never stops the node runtime. */
  closeView() {
    void this.closeViewInternal(true, true);
  }

  private async closeViewInternal(clearPending: boolean, closeRemote: boolean): Promise<void> {
    const state = this.viewer.getSnapshot();
    if (state.kind === 'closed' || state.kind === 'closing') {
      if (clearPending) this.pendingWorker = null;
      return;
    }
    if (clearPending) this.pendingWorker = null;
    const key =
      state.kind === 'showing' || state.kind === 'opening' || state.kind === 'failed'
        ? state.appKey
        : (this.activeKey ?? null);
    const name =
      state.kind === 'showing' || state.kind === 'opening' || state.kind === 'failed'
        ? state.appName
        : null;
    const previous = { key: this.activeKey, session: this.activeSession };
    const closingId = ++this.openCounter;
    if (key) {
      this.viewer.setState({ kind: 'closing', appKey: key, appName: name, openId: closingId });
    } else {
      this.viewer.setState({ kind: 'closed' });
      return;
    }
    await new Promise<void>(resolve => {
      this.enqueue(async () => {
        const session = previous.session;
        const generation = session?.ref.generation ?? null;
        try {
          await this.deps.host.destroyCurrentView();
        } catch {
          // continue cleanup
        }
        if (closeRemote) {
          await this.attemptRemoteClose(previous.key, session, generation);
        }
        try {
          await this.deps.host.clearWebStorage(session?.ref.origin ?? null);
        } catch {
          // cleanup best effort
        }
        if (
          this.activeKey === previous.key &&
          this.activeSession === previous.session
        ) {
          this.activeKey = null;
          this.activeSession = null;
        }
        if (
          this.displayedKey === previous.key &&
          this.displayedSession === previous.session
        ) {
          this.displayedKey = null;
          this.displayedSession = null;
        }
        const current = this.viewer.getSnapshot();
        if (current.kind === 'closing' && current.openId === closingId) {
          this.viewer.setState({ kind: 'closed' });
        }
        resolve();
      });
    });
  }

  private beginOpen(session: NodeSession, mode: OpenMode, source: OpenSource) {
    const generation = session.ref.generation;
    const key = mode.key;
    const appName =
      this.list.getSnapshot().apps.find(app => app.key === key)?.name ?? null;
    const previous = { key: this.displayedKey, session: this.displayedSession };
    const openId = ++this.openCounter;
    this.viewer.setState({ kind: 'opening', appKey: key, appName, openId });
    this.activeKey = key;
    this.activeSession = session;
    this.activeSource = source;
    this.enqueue(() => this.performOpen(session, generation, mode, source, previous, openId));
  }

  private async performOpen(
    session: NodeSession,
    generation: number,
    mode: OpenMode,
    source: OpenSource,
    previous: { key: string | null; session: NodeSession | null },
    openId: number,
  ) {
    if (!this.isCurrentOpen(generation, openId)) return;
    let appName = this.viewer.getSnapshot().kind === 'opening'
      ? (this.viewer.getSnapshot() as { appName: string | null }).appName
      : null;
    try {
      // 1. Drop old view, close remote with original session, clear site data.
      await this.deps.host.destroyCurrentView().catch(() => undefined);
      if (!this.isCurrentOpen(generation, openId)) return;
      if (previous.key) {
        await this.attemptRemoteClose(
          previous.key,
          previous.session,
          previous.session?.ref.generation ?? null,
        );
      }
      if (
        this.displayedKey === previous.key &&
        this.displayedSession === previous.session
      ) {
        this.displayedKey = null;
        this.displayedSession = null;
      }
      await this.deps.host
        .clearWebStorage(previous.session?.ref.origin ?? session.ref.origin)
        .catch(() => undefined);
      if (!this.isCurrentOpen(generation, openId)) return;

      // 2. Get an open record.
      let record;
      if (mode.kind === 'worker-record') {
        if (session.relayAccess != null) {
          record = await this.deps.repository.openApp(session, mode.key);
        } else if (AppLaunchPolicy.ticketUsable(mode.record, this.now())) {
          record = mode.record;
        } else {
          record = await this.deps.repository.openApp(session, mode.key);
        }
      } else {
        record = await this.deps.repository.openApp(session, mode.key);
      }
      if (!this.isCurrentOpen(generation, openId)) return;
      appName = record.app?.name || appName || mode.key;
      const currentOpening = this.viewer.getSnapshot();
      if (currentOpening.kind === 'opening' && currentOpening.openId === openId) {
        this.viewer.setState({ ...currentOpening, appName });
      }

      // 3. Credential-free exchange; validate origin/cookies and write.
      const exchange: AppLaunchExchange = await this.deps.repository.launchFromRecord(
        session,
        record,
        mode.key,
      );
      if (!this.isCurrentOpen(generation, openId)) return;
      const contextUrl = AppLaunchPolicy.cookieContextUrl(session.ref.origin, exchange.entry);
      const written = await this.deps.host.writeCookies(contextUrl, exchange.cookies);
      if (!this.isCurrentOpen(generation, openId)) return;
      if (!written) {
        throw new AppFailure('写入应用会话 Cookie 失败，请重新打开应用', 'cookie_write_failed');
      }

      // 4. Do not create a WebView while backgrounded/modal-blocked.
      if (!this.uiVisible) {
        await this.deps.host.clearWebStorage(session.ref.origin).catch(() => undefined);
        if (source === 'worker' && this.isCurrentOpen(generation, openId)) {
          this.pendingWorker = { generation, key: mode.key };
        }
        if (this.isCurrentOpen(generation, openId)) {
          this.viewer.setState({ kind: 'closed' });
          if (this.activeKey === mode.key) this.activeKey = null;
          if (this.activeSession === session) this.activeSession = null;
        }
        return;
      }

      if (!this.isCurrentOpen(generation, openId)) return;
      this.displayedKey = mode.key;
      this.displayedSession = session;
      this.viewer.setState({
        kind: 'showing',
        appKey: mode.key,
        appName: appName ?? mode.key,
        openId,
        generation,
        origin: session.ref.origin,
        entry: exchange.entry,
        builtin: Boolean(record.app?.builtin),
        registerTasksBridge: shouldRegisterTasksBridge(
          mode.key,
          Boolean(record.app?.builtin),
        ),
      });
    } catch (error) {
      if (!this.isCurrentOpen(generation, openId)) return;
      if (error instanceof HarnessError && error.isNodeAuthRejected) {
        this.deps.onAuthFailure(session, error);
        return;
      }
      await this.failOpen(session, generation, openId, mode.key, appName, friendlyAppMessage(error));
    }
  }

  private async failOpen(
    session: NodeSession,
    generation: number,
    openId: number,
    key: string,
    appName: string | null,
    message: string,
  ) {
    if (!this.isCurrentOpen(generation, openId)) return;
    const failedId = ++this.openCounter;
    this.viewer.setState({
      kind: 'failed',
      appKey: key,
      appName,
      message,
      openId: failedId,
      retryable: true,
    });
    await this.deps.host.clearWebStorage(session.ref.origin).catch(() => undefined);
  }

  private async attemptRemoteClose(
    key: string | null,
    session: NodeSession | null,
    generation: number | null,
  ) {
    if (!key || !session || generation == null) return;
    if (!this.isCurrentGen(generation) || this.deps.currentSession() !== session) {
      return;
    }
    const result = await withTimeout(
      this.deps.repository.closeApp(session, key).then(() => true),
      this.deps.closeTimeoutMs ?? 2500,
    );
    if (!result) this.setCloseUnconfirmed();
  }

  private setCloseUnconfirmed() {
    this.list.update(prev => ({
      ...prev,
      notice: '已在本机关闭，节点未确认',
    }));
  }

  onWebLoadFailed(openId: number, message: string) {
    this.failShowing(openId, message);
  }

  onWebSslError(openId: number) {
    this.failShowing(openId, '系统不信任节点证书，聊天仍可使用');
  }

  onRenderProcessGone(openId: number) {
    this.failShowing(openId, '应用渲染进程已退出，请重新打开应用');
  }

  private failShowing(openId: number, message: string) {
    const state = this.viewer.getSnapshot();
    if (state.kind !== 'showing' || state.openId !== openId) return;
    const session = this.activeSession;
    if (!this.isCurrentGen(state.generation)) return;
    const failedId = ++this.openCounter;
    this.displayedKey = null;
    this.displayedSession = null;
    this.viewer.setState({
      kind: 'failed',
      appKey: state.appKey,
      appName: state.appName,
      message,
      openId: failedId,
      retryable: true,
    });
    this.enqueue(async () => {
      await this.deps.host.destroyCurrentView().catch(() => undefined);
      await this.attemptRemoteClose(state.appKey, session, state.generation);
      await this.deps.host.clearWebStorage(session?.ref.origin ?? null).catch(() => undefined);
    });
  }

  onChatEvent(generation: number, event: ChatEvent) {
    if (event.type !== 'app-open') return;
    const session = this.deps.currentSession();
    if (!session || session.ref.generation !== generation || !this.isCurrentGen(generation)) {
      return;
    }
    const record = AppsParser.parseWorkerOpenEvent(event.raw);
    if (!record) return;
    const key = record.app?.key ?? '';
    if (!AppKeys.parse(key)) return;
    const signature = `${generation}:${JSON.stringify(event.raw).slice(0, 160)}:${key}`;
    if (this.seenWorkerEvents.has(signature)) return;
    this.seenWorkerEvents.add(signature);
    if (this.seenWorkerEvents.size > 64) {
      const first = this.seenWorkerEvents.values().next().value;
      if (typeof first === 'string') this.seenWorkerEvents.delete(first);
    }
    const state = this.viewer.getSnapshot();
    const sameOpening = state.kind === 'opening' && state.appKey === key;
    const sameShowing =
      state.kind === 'showing' &&
      state.appKey === key &&
      state.generation === generation;
    if (sameOpening || sameShowing) return;
    if (!this.uiVisible) {
      this.pendingWorker = { generation, key };
      return;
    }
    this.deps.onOpenRequested?.(key);
    this.beginOpen(session, { kind: 'worker-record', key, record }, 'worker');
  }

  setUiVisible(visible: boolean) {
    this.uiVisible = visible;
    if (!visible || !this.pendingWorker) return;
    const pending = this.pendingWorker;
    this.pendingWorker = null;
    if (!this.isCurrentGen(pending.generation)) return;
    const session = this.deps.currentSession();
    if (!session || session.ref.generation !== pending.generation) return;
    const state = this.viewer.getSnapshot();
    if (
      (state.kind === 'opening' && state.appKey === pending.key) ||
      (state.kind === 'showing' && state.appKey === pending.key)
    ) {
      return;
    }
    this.deps.onOpenRequested?.(pending.key);
    this.beginOpen(session, { kind: 'worker-key', key: pending.key }, 'worker');
  }

  onSessionReset(generation: number) {
    const oldSession = this.activeSession;
    const oldOrigin = oldSession?.ref.origin ?? null;
    this.pendingWorker = null;
    this.listSeq += 1;
    this.openCounter += 1;
    this.activeKey = null;
    this.activeSession = null;
    this.displayedKey = null;
    this.displayedSession = null;
    this.viewer.setState({ kind: 'closed' });
    this.list.setState(listInitial());
    this.seenWorkerEvents.clear();
    this.enqueue(async () => {
      await this.deps.host.destroyCurrentView().catch(() => undefined);
      await this.deps.host.clearWebStorage(oldOrigin).catch(() => undefined);
    });
    void generation;
  }

  onHostRecreated() {
    const state = this.viewer.getSnapshot();
    if (state.kind === 'showing' || state.kind === 'opening') {
      this.refreshActiveApp();
    }
  }

  dispose() {
    this.disposed = true;
    this.pendingWorker = null;
    void this.deps.host.destroyCurrentView().catch(() => undefined);
  }
}

function friendlyAppMessage(error: unknown): string {
  if (error instanceof AppFailure) return error.message || '应用操作失败';
  if (error instanceof HarnessError) {
    if (error.certificate) return '节点证书不受信任';
    if (error.status === 401) return '节点凭据被拒绝（401）';
    if (error.status === 403) return '权限不足（403）';
    if (error.network) return error.message || '网络错误';
    return error.message || '操作失败';
  }
  return error instanceof Error ? error.message || '操作失败' : '操作失败';
}

export { AppsRepository };
