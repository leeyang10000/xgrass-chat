import {
  arr,
  bool,
  int,
  intOrNull,
  JsonObject,
  long,
  obj,
  objectArray,
  str,
  strOrNull,
} from './json';
import {
  ApprovalAsk,
  AttachmentRef,
  ChatEvent,
  HistoryPayload,
  PlanCard,
  PlanReviewAsk,
  PresentedFile,
  QuestionAsk,
  QuestionSpec,
  ReminderRef,
  ScheduleRecord,
  scheduleFromJson,
  TaskCard,
  taskCardFromJson,
  TaskReportCard,
  taskReportFromJson,
  TodoItem,
  parseChatEvent,
} from './models';

export interface UserEntry {
  kind: 'user';
  id: string;
  text: string;
  timestamp: number;
  attachments: AttachmentRef[];
  reminder: ReminderRef | null;
  plan: boolean;
  serverId: string | null;
}

export interface ToolUi {
  id: string;
  name: string;
  title: string | null;
  args: JsonObject;
  content: string;
  isError: boolean;
  running: boolean;
  todos: TodoItem[];
}

export interface AssistantEntry {
  kind: 'assistant';
  id: string;
  timestamp: number;
  thinking: string;
  thinkingRunning: boolean;
  text: string;
  tools: ToolUi[];
  planCards: PlanCard[];
  taskCards: TaskCard[];
  taskReports: TaskReportCard[];
  presented: PresentedFile[];
  cards: ScheduleRecord[];
  error: string | null;
  stopReason: string;
  durationMs: number;
  live: boolean;
  finalized: boolean;
  retryText: string | null;
  notice: string | null;
}

export interface CompactEntry {
  kind: 'compact';
  id: string;
  timestamp: number;
  count: number;
  summary: string;
  live: boolean;
}

export interface ReminderEntry {
  kind: 'reminder';
  id: string;
  schedule: ScheduleRecord;
  occurrenceAt: number | null;
  prompt: string;
}

export interface JobEntry {
  kind: 'job';
  id: string;
  label: string;
  status: string;
  output: string | null;
  timestamp: number;
}

export type ChatEntry =
  | UserEntry
  | AssistantEntry
  | CompactEntry
  | ReminderEntry
  | JobEntry;

export interface QueuedMessage {
  id: string;
  text: string;
  attachments: Array<{
    name: string;
    bytes: Uint8Array;
    mime: string | null;
    uri: string | null;
    size: number;
  }>;
  plan: boolean;
}

export interface ChatState {
  entries: ChatEntry[];
  schedules: ScheduleRecord[];
  busy: boolean;
  queued: QueuedMessage[];
  streamStatus: string;
  streamGeneration: number;
  approvals: ApprovalAsk[];
  questions: QuestionAsk[];
  planReviews: PlanReviewAsk[];
  todos: TodoItem[];
  planModeActive: boolean;
  planModePending: boolean;
  pressureTokens: number | null;
  contextWindow: number | null;
  hasMore: boolean;
  beforeSeq: number | null;
  loadingHistory: boolean;
  loadingOlder: boolean;
  historyError: string | null;
  draft: string;
  draftAttachments: Array<{
    name: string;
    bytes: Uint8Array;
    mime: string | null;
    uri: string | null;
    size: number;
  }>;
  submitting: boolean;
  submitError: string | null;
  notice: string | null;
  /** Set when the current generation was reset by node switch/auth loss. */
  generationResetAt: number | null;
}

export function emptyChatState(generation = 0): ChatState {
  return {
    entries: [],
    schedules: [],
    busy: false,
    queued: [],
    streamStatus: 'idle',
    streamGeneration: generation,
    approvals: [],
    questions: [],
    planReviews: [],
    todos: [],
    planModeActive: false,
    planModePending: false,
    pressureTokens: null,
    contextWindow: null,
    hasMore: false,
    beforeSeq: null,
    loadingHistory: false,
    loadingOlder: false,
    historyError: null,
    draft: '',
    draftAttachments: [],
    submitting: false,
    submitError: null,
    notice: null,
    generationResetAt: null,
  };
}

export function contextPercent(state: ChatState): number | null {
  if (
    state.contextWindow == null ||
    state.contextWindow <= 0 ||
    state.pressureTokens == null ||
    state.pressureTokens <= 0
  ) {
    return null;
  }
  return Math.max(
    0,
    Math.min(100, Math.floor((state.pressureTokens * 100) / state.contextWindow)),
  );
}

export function runningTasks(state: ChatState): TaskCard[] {
  const seen = new Set<number>();
  const result: TaskCard[] = [];
  for (const entry of state.entries) {
    if (entry.kind !== 'assistant') continue;
    for (const card of entry.taskCards) {
      if (
        ['pending', 'running', 'waiting_user', 'sleeping'].includes(card.status) &&
        !seen.has(card.taskId)
      ) {
        seen.add(card.taskId);
        result.push(card);
      }
    }
  }
  return result;
}

export function allTasks(state: ChatState): TaskCard[] {
  const seen = new Set<number>();
  const result: TaskCard[] = [];
  for (const entry of state.entries) {
    if (entry.kind !== 'assistant') continue;
    for (const card of entry.taskCards) {
      if (!seen.has(card.taskId)) {
        seen.add(card.taskId);
        result.push(card);
      }
    }
  }
  return result;
}

function parseTodos(details: JsonObject | null): TodoItem[] {
  if (!details) return [];
  const list = objectArray(details, 'todos').map(item => ({
    id: str(item, 'id'),
    content: str(item, 'content'),
    status: str(item, 'status', 'pending'),
  }));
  return list.length ? list : [];
}

function parseAttachments(item: JsonObject): AttachmentRef[] {
  const out: AttachmentRef[] = [];
  for (const raw of objectArray(item, 'attachments')) {
    const path = str(raw, 'path');
    const name =
      str(raw, 'name') ||
      path.split('/').pop()?.split('\\').pop() ||
      '';
    if (!path && !name) continue;
    const size = raw.size != null && typeof raw.size === 'number' ? Math.trunc(raw.size) : null;
    out.push({ name, path, size, previewUrl: strOrNull(raw, 'previewUrl') });
  }
  return out;
}

function makeAssistant(partial: Partial<AssistantEntry> & { id: string; timestamp: number }): AssistantEntry {
  return {
    kind: 'assistant',
    id: partial.id,
    timestamp: partial.timestamp,
    thinking: partial.thinking ?? '',
    thinkingRunning: partial.thinkingRunning ?? false,
    text: partial.text ?? '',
    tools: partial.tools ?? [],
    planCards: partial.planCards ?? [],
    taskCards: partial.taskCards ?? [],
    taskReports: partial.taskReports ?? [],
    presented: partial.presented ?? [],
    cards: partial.cards ?? [],
    error: partial.error ?? null,
    stopReason: partial.stopReason ?? 'stop',
    durationMs: partial.durationMs ?? 0,
    live: partial.live ?? false,
    finalized: partial.finalized ?? false,
    retryText: partial.retryText ?? null,
    notice: partial.notice ?? null,
  };
}

export function stateFromHistory(
  payload: HistoryPayload,
  generation: number,
  keepLive?: AssistantEntry | null,
): ChatState {
  const entries: ChatEntry[] = [];
  let index = 0;
  let roundStart: number | null = null;
  for (const item of payload.messages) {
    const role = str(item, 'role');
    if (role === 'compact') {
      entries.push({
        kind: 'compact',
        id: `history-compact-${index++}`,
        timestamp: long(item, 'timestamp'),
        count: int(item, 'count'),
        summary: str(item, 'summary'),
        live: false,
      });
    } else if (role === 'job') {
      const ts = long(item, 'timestamp');
      const label = str(item, 'label') || '后台任务';
      entries.push(
        makeAssistant({
          id: `history-job-${index++}`,
          timestamp: roundStart ?? ts,
          tools: [
            {
              id: `job-${str(item, 'jobId')}`,
              name: 'job',
              title: label,
              args: {},
              content: str(item, 'output'),
              isError: false,
              running: false,
              todos: [],
            },
          ],
          finalized: true,
        }),
      );
    } else if (role === 'user') {
      const ts = long(item, 'timestamp');
      roundStart = ts;
      const reminderObj = obj(item, 'reminder');
      if (reminderObj) {
        const scheduleId = strOrNull(reminderObj, 'scheduleId');
        const title = strOrNull(reminderObj, 'title');
        const prompt = strOrNull(reminderObj, 'prompt');
        const found = payload.schedules.find(
          s => (scheduleId != null && s.id === scheduleId) || (title != null && s.title === title),
        );
        const schedule: ScheduleRecord =
          found ??
          {
            id: scheduleId ?? `reminder-${index}`,
            title: title ?? '自动任务',
            prompt: prompt ?? '',
            rrule: '',
            target: 'this_session',
            frequency: '已触发',
            timeZone: '',
            createdAt: ts,
            updatedAt: ts,
            nextAt: null,
            lastFiredAt: null,
            lastOccurrenceAt: null,
          };
        entries.push({
          kind: 'reminder',
          id: `history-reminder-${index++}`,
          schedule: {
            ...schedule,
            prompt: prompt && prompt.length ? prompt : schedule.prompt,
          },
          occurrenceAt:
            reminderObj.occurrenceAt != null && typeof reminderObj.occurrenceAt === 'number'
              ? Math.trunc(reminderObj.occurrenceAt)
              : ts,
          prompt: prompt ?? '',
        });
      } else {
        entries.push({
          kind: 'user',
          id: `history-user-${index++}`,
          text: str(item, 'text'),
          timestamp: ts,
          attachments: parseAttachments(item),
          reminder: null,
          plan: bool(item, 'plan'),
          serverId: null,
        });
      }
    } else if (role === 'assistant') {
      const ts = long(item, 'timestamp');
      const rawTools = objectArray(item, 'tools');
      const tools: ToolUi[] = rawTools.map((t, i) => ({
        id: str(t, 'id') || `tool-${index}-${i}`,
        name: str(t, 'name'),
        title: null,
        args: obj(t, 'args') ?? {},
        content: str(t, 'content'),
        isError: bool(t, 'isError'),
        running: false,
        todos: parseTodos(obj(t, 'details')),
      }));
      const planCards: PlanCard[] = [];
      const taskCards: TaskCard[] = [];
      const presented: PresentedFile[] = [];
      const schedules: ScheduleRecord[] = [];
      for (const t of rawTools) {
        const details = obj(t, 'details');
        if (!details) continue;
        const plan = strOrNull(details, 'plan');
        if (plan || str(t, 'name') === 'exit_plan_mode') {
          planCards.push({
            id: `plan-${str(t, 'id')}`,
            title: str(details, 'title', '计划'),
            path: strOrNull(details, 'path'),
            plan: plan ?? null,
          });
        }
        const single = obj(details, 'taskCard');
        if (single) taskCards.push(taskCardFromJson(single));
        for (const c of objectArray(details, 'taskCards')) taskCards.push(taskCardFromJson(c));
        for (const f of objectArray(details, 'files')) {
          const path = str(f, 'path');
          if (path) presented.push({ path, description: strOrNull(f, 'description') });
        }
        const schedule = obj(details, 'schedule');
        if (schedule) schedules.push(scheduleFromJson(schedule));
      }
      const reportObj = obj(item, 'taskReport');
      const report = reportObj ? taskReportFromJson(reportObj) : null;
      const assistant = makeAssistant({
        id: `history-assistant-${index++}`,
        timestamp: roundStart ?? ts,
        thinking: str(item, 'thinking'),
        text: report ? '' : str(item, 'text'),
        tools,
        planCards,
        taskCards,
        taskReports: report ? [report] : [],
        presented,
        cards: schedules,
        error: strOrNull(item, 'error'),
        stopReason: str(item, 'stopReason', 'stop'),
        durationMs: Math.max(0, ts - (roundStart ?? ts)),
        finalized: true,
      });
      const prev = entries[entries.length - 1];
      if (prev && prev.kind === 'assistant' && isReportOnlyAssistant(prev)) {
        entries[entries.length - 1] = foldReportIntoReply(prev, assistant);
      } else if (prev && prev.kind === 'assistant' && !report) {
        entries[entries.length - 1] = {
          ...prev,
          thinking: [prev.thinking, assistant.thinking].filter(s => s.trim()).join('\n'),
          text: [prev.text, assistant.text].filter(s => s.trim()).join('\n'),
          tools: [...prev.tools, ...assistant.tools],
          planCards: assistant.planCards.length ? assistant.planCards : prev.planCards,
          taskCards: mergeTaskCards(prev.taskCards, assistant.taskCards),
          taskReports: [...prev.taskReports, ...assistant.taskReports],
          presented: [...prev.presented, ...assistant.presented],
          cards: [...prev.cards, ...assistant.cards],
          error: assistant.error ?? prev.error,
          stopReason: assistant.stopReason || prev.stopReason,
        };
      } else {
        entries.push(assistant);
      }
    }
  }
  const last = entries[entries.length - 1];
  const prior = entries[entries.length - 2];
  if (
    last?.kind === 'assistant' &&
    prior?.kind === 'assistant' &&
    isReportOnlyAssistant(last) &&
    last.taskReports.some(report => prior.taskCards.some(card => card.taskId === report.taskId))
  ) {
    entries.splice(entries.length - 2, 2, foldReportIntoReply(last, prior));
  }
  if (keepLive && keepLive.live) entries.push(keepLive);
  const stats = obj(payload.raw, 'stats');
  return {
    ...emptyChatState(generation),
    entries,
    schedules: payload.schedules,
    hasMore: payload.hasMore,
    beforeSeq: payload.beforeSeq,
    contextWindow: stats && stats.contextWindow != null ? long(stats, 'contextWindow') : null,
    pressureTokens:
      stats && stats.pressureTokens != null ? long(stats, 'pressureTokens') : null,
    streamGeneration: generation,
  };
}

export function prependHistory(state: ChatState, payload: HistoryPayload): ChatState {
  const older = stateFromHistory(payload, state.streamGeneration);
  return {
    ...state,
    entries: [...older.entries, ...state.entries],
    schedules: mergeSchedules(older.schedules, state.schedules),
    hasMore: payload.hasMore,
    beforeSeq: payload.beforeSeq,
    loadingOlder: false,
    historyError: null,
  };
}

function mergeTaskCards(old: TaskCard[], incoming: TaskCard[]): TaskCard[] {
  const result = [...old];
  for (const card of incoming) {
    const idx = result.findIndex(item => item.taskId === card.taskId);
    if (idx >= 0) result[idx] = card;
    else result.push(card);
  }
  return result;
}

function mergeSchedules(a: ScheduleRecord[], b: ScheduleRecord[]): ScheduleRecord[] {
  const map = new Map<string, ScheduleRecord>();
  for (const item of [...a, ...b]) {
    map.set(item.id || item.title + item.prompt, item);
  }
  return Array.from(map.values());
}

function isReportOnlyAssistant(entry: AssistantEntry): boolean {
  return (
    entry.taskReports.length > 0 &&
    !entry.text.trim() &&
    entry.tools.length === 0 &&
    !entry.thinking.trim() &&
    entry.taskCards.length === 0 &&
    entry.planCards.length === 0 &&
    entry.cards.length === 0
  );
}

function foldReportIntoReply(reportRow: AssistantEntry, reply: AssistantEntry): AssistantEntry {
  const reports = [...reportRow.taskReports];
  for (const report of reply.taskReports) {
    if (!reports.some(value => value.taskId === report.taskId)) reports.push(report);
  }
  return {
    ...reply,
    taskReports: reports,
    presented: [...reportRow.presented, ...reply.presented],
  };
}

function lastLive(state: ChatState): AssistantEntry | null {
  for (let i = state.entries.length - 1; i >= 0; i--) {
    const entry = state.entries[i];
    if (entry.kind === 'assistant' && entry.live) return entry;
  }
  return null;
}

function updateLatestAssistant(
  entries: ChatEntry[],
  transform: (entry: AssistantEntry) => AssistantEntry,
): ChatEntry[] {
  let idx = -1;
  for (let i = entries.length - 1; i >= 0; i--) {
    const entry = entries[i];
    if (entry.kind === 'assistant' && entry.live) {
      idx = i;
      break;
    }
  }
  if (idx < 0) {
    for (let i = entries.length - 1; i >= 0; i--) {
      if (entries[i].kind === 'assistant') {
        idx = i;
        break;
      }
    }
  }
  if (idx < 0) return entries;
  const next = [...entries];
  next[idx] = transform(next[idx] as AssistantEntry);
  return next;
}

function withLive(
  state: ChatState,
  transform: (entry: AssistantEntry) => AssistantEntry,
  now: number,
): ChatState {
  const list = [...state.entries];
  let idx = -1;
  for (let i = list.length - 1; i >= 0; i--) {
    const entry = list[i];
    if (entry.kind === 'assistant' && entry.live) {
      idx = i;
      break;
    }
  }
  if (idx >= 0) {
    list[idx] = transform(list[idx] as AssistantEntry);
  } else {
    const last = list[list.length - 1];
    if (last?.kind === 'assistant' && !last.live && isReportOnlyAssistant(last)) {
      list[list.length - 1] = transform({
        ...last,
        live: true,
        finalized: false,
        durationMs: 0,
      });
    } else {
      const base = makeAssistant({
        id: `live-${state.streamGeneration}-${now}`,
        timestamp: now,
        live: true,
      });
      list.push(transform(base));
    }
  }
  return { ...state, entries: list };
}

function parseAgentTaskId(agent: JsonObject): number | null {
  if (agent.taskId != null) return int(agent, 'taskId');
  if (agent.task_id != null) return int(agent, 'task_id');
  return null;
}

function applyTaskStatus(state: ChatState, taskId: number | null, status: string): ChatState {
  if (taskId == null) return state;
  const existing = allTasks(state).find(card => card.taskId === taskId);
  if (!existing) return state;
  return upsertTaskCard(state, { ...existing, status });
}

function upsertTaskCard(state: ChatState, card: TaskCard): ChatState {
  let found = false;
  const entries = state.entries.map(entry => {
    if (entry.kind !== 'assistant') return entry;
    const idx = entry.taskCards.findIndex(item => item.taskId === card.taskId);
    if (idx < 0) return entry;
    found = true;
    if (
      entry.taskCards[idx].status === card.status &&
      entry.taskCards[idx].capability === card.capability &&
      entry.taskCards[idx].capabilityApp === card.capabilityApp
    ) {
      return entry;
    }
    const nextCards = [...entry.taskCards];
    nextCards[idx] = card;
    return { ...entry, taskCards: nextCards };
  });
  if (found) return { ...state, entries };
  const list = [...entries];
  let idx = -1;
  for (let i = list.length - 1; i >= 0; i--) {
    const e = list[i];
    if (e.kind === 'assistant' && e.live) {
      idx = i;
      break;
    }
  }
  if (idx < 0) {
    for (let i = list.length - 1; i >= 0; i--) {
      if (list[i].kind === 'assistant') {
        idx = i;
        break;
      }
    }
  }
  if (idx >= 0) {
    const a = list[idx] as AssistantEntry;
    list[idx] = { ...a, taskCards: [...a.taskCards, card] };
    return { ...state, entries: list };
  }
  list.push(
    makeAssistant({
      id: `task-${card.taskId}`,
      timestamp: Date.now(),
      taskCards: [card],
      finalized: true,
    }),
  );
  return { ...state, entries: list };
}

function computePressure(raw: JsonObject): number | null {
  if (raw.pressure_tokens != null && typeof raw.pressure_tokens === 'number') {
    return Math.trunc(raw.pressure_tokens);
  }
  if (raw.input_tokens == null || typeof raw.input_tokens !== 'number') return null;
  const input = Math.trunc(raw.input_tokens);
  const cacheRead = typeof raw.cache_read_tokens === 'number' ? Math.trunc(raw.cache_read_tokens) : 0;
  const cacheWrite =
    typeof raw.cache_write_tokens === 'number' ? Math.trunc(raw.cache_write_tokens) : 0;
  return input + cacheRead + cacheWrite;
}

function applyUserEvent(state: ChatState, event: ChatEvent, now: number): ChatState {
  if (
    event.id &&
    state.entries.some(entry => entry.kind === 'user' && entry.serverId === event.id)
  ) {
    return state;
  }
  const attachments: AttachmentRef[] = objectArray(event.raw, 'attachments').map(item => ({
    name: str(item, 'name'),
    path: str(item, 'path'),
    size: item.size != null && typeof item.size === 'number' ? Math.trunc(item.size) : null,
    previewUrl: strOrNull(item, 'previewUrl'),
  }));
  const plan = bool(event.raw, 'plan');
  let index = state.entries.length - 1;
  while (index >= 0) {
    const candidate = state.entries[index];
    if (
      candidate.kind === 'assistant' &&
      candidate.live &&
      !candidate.finalized &&
      candidate.text === '' &&
      candidate.thinking === '' &&
      candidate.tools.length === 0
    ) {
      index -= 1;
      continue;
    }
    break;
  }
  const candidate = index >= 0 ? state.entries[index] : undefined;
  if (candidate && candidate.kind === 'user' && candidate.serverId == null && candidate.text === event.text) {
    const next = [...state.entries];
    next[index] = {
      ...candidate,
      serverId: event.id,
      attachments: candidate.attachments.length ? candidate.attachments : attachments,
      plan: candidate.plan || plan,
    };
    return { ...state, entries: next };
  }
  const entry: UserEntry = {
    kind: 'user',
    id: event.id || `user-${now}`,
    text: event.text,
    timestamp: now,
    attachments,
    reminder: null,
    plan,
    serverId: event.id || null,
  };
  return { ...state, entries: [...state.entries, entry] };
}

function applyLiveSnapshot(state: ChatState, event: ChatEvent, now: number): ChatState {
  const raw = event.raw;
  const busy = bool(raw, 'busy');
  if (!busy) {
    return {
      ...state,
      busy: false,
      approvals: [],
      questions: [],
      planReviews: [],
    };
  }
  const thinking = str(raw, 'thinking');
  const text = str(raw, 'text');
  const tools: ToolUi[] = objectArray(raw, 'tools').map((t, index) => ({
    id: str(t, 'tool_call_id') || `tool-${index}`,
    name: str(t, 'tool_name'),
    title: null,
    args: obj(t, 'args') ?? {},
    content: str(t, 'content'),
    isError: bool(t, 'is_error'),
    running: bool(t, 'running', true),
    todos: parseTodos(obj(t, 'details')),
  }));
  const approvals: ApprovalAsk[] = objectArray(raw, 'approvals').map(a => ({
    requestId: str(a, 'request_id'),
    toolName: str(a, 'tool_name'),
    permissions: str(a, 'permissions'),
    justification: str(a, 'justification'),
    command: strOrNull(a, 'command'),
    rememberable: bool(a, 'rememberable'),
  }));
  const questions: QuestionAsk[] = objectArray(raw, 'questions').map(q => ({
    requestId: str(q, 'request_id'),
    questions: objectArray(q, 'questions').map((spec, i) => {
      const id = str(spec, 'id') || `q${i + 1}`;
      return {
        id,
        question: str(spec, 'question'),
        header: strOrNull(spec, 'header'),
        options: objectArray(spec, 'options').map(o => ({
          label: str(o, 'label'),
          description: strOrNull(o, 'description'),
        })),
        multiSelect: bool(spec, 'multi_select'),
      };
    }),
  }));
  const reviews: PlanReviewAsk[] = objectArray(raw, 'plan_reviews').map(r => ({
    requestId: str(r, 'request_id'),
    plan: str(r, 'plan'),
    title: str(r, 'title'),
    path: strOrNull(r, 'path'),
  }));
  let existingIndex = -1;
  for (let i = state.entries.length - 1; i >= 0; i--) {
    const entry = state.entries[i];
    if (entry.kind === 'assistant' && entry.live) {
      existingIndex = i;
      break;
    }
  }
  const base =
    existingIndex >= 0
      ? (state.entries[existingIndex] as AssistantEntry)
      : makeAssistant({
          id: `live-${state.streamGeneration}-${now}`,
          timestamp: now,
          live: true,
        });
  const hydrated: AssistantEntry = {
    ...base,
    thinking,
    thinkingRunning: thinking.length > 0 || tools.some(t => t.running),
    text,
    tools,
    live: true,
    finalized: false,
  };
  const entries =
    existingIndex >= 0
      ? state.entries.map((entry, idx) => (idx === existingIndex ? hydrated : entry))
      : [...state.entries, hydrated];
  const lastTodoTool = [...tools].reverse().find(t => t.name === 'todo_write');
  return {
    ...state,
    entries,
    busy: true,
    approvals,
    questions,
    planReviews: reviews,
    todos: lastTodoTool ? lastTodoTool.todos : state.todos,
  };
}

function applyToolEnd(state: ChatState, event: ChatEvent): ChatState {
  const details = event.details;
  const todos = parseTodos(details);
  let planCard: PlanCard | null = null;
  const newTasks: TaskCard[] = [];
  const files: PresentedFile[] = [];
  let schedule: ScheduleRecord | null = null;
  if (details) {
    const plan = strOrNull(details, 'plan');
    if (plan || event.toolName === 'exit_plan_mode') {
      planCard = {
        id: `plan-${event.toolCallId}`,
        title: str(details, 'title', '计划'),
        path: strOrNull(details, 'path'),
        plan: plan ?? null,
      };
    }
    const single = obj(details, 'taskCard');
    if (single) {
      const card = taskCardFromJson(single);
      if (card.taskId > 0) newTasks.push(card);
    }
    for (const c of objectArray(details, 'taskCards')) {
      const card = taskCardFromJson(c);
      if (card.taskId > 0) newTasks.push(card);
    }
    if (event.toolName === 'present' || arr(details, 'files').length > 0) {
      for (const f of objectArray(details, 'files')) {
        const path = str(f, 'path');
        if (path) files.push({ path, description: strOrNull(f, 'description') });
      }
    }
    const scheduleObj = obj(details, 'schedule');
    if (scheduleObj) schedule = scheduleFromJson(scheduleObj);
  }
  let next = withLive(
    state,
    a => {
      const existing = a.tools.some(t => t.id === event.toolCallId);
      const updatedTools = existing
        ? a.tools.map(t =>
            t.id === event.toolCallId
              ? {
                  ...t,
                  name: event.toolName || t.name,
                  content: event.content || t.content,
                  isError: event.isError,
                  running: false,
                  todos: todos.length ? todos : t.todos,
                }
              : t,
          )
        : [
            ...a.tools,
            {
              id: event.toolCallId || `tool-${a.tools.length}`,
              name: event.toolName,
              title: null,
              args: {},
              content: event.content,
              isError: event.isError,
              running: false,
              todos,
            },
          ];
      return {
        ...a,
        tools: updatedTools,
        planCards:
          planCard && !a.planCards.some(p => p.id === planCard!.id)
            ? [...a.planCards, planCard]
            : a.planCards,
        taskCards: mergeTaskCards(a.taskCards, newTasks),
        presented: [...a.presented, ...files].filter(
          (item, idx, list) => list.findIndex(f => f.path === item.path) === idx,
        ),
        cards:
          schedule && !a.cards.some(c => c.id === schedule!.id)
            ? [...a.cards, schedule]
            : a.cards,
      };
    },
    Date.now(),
  );
  if (todos.length) next = { ...next, todos };
  if (schedule) next = { ...next, schedules: mergeSchedules(next.schedules, [schedule]) };
  return next;
}

function applySubagentEvent(state: ChatState, event: ChatEvent, settled: boolean): ChatState {
  const agent = event.agent;
  if (!agent) return state;
  const taskId = parseAgentTaskId(agent);
  if (taskId == null) return state;
  let status: string;
  if (settled) {
    const stopReason = str(agent, 'stopReason');
    status =
      stopReason === 'completed'
        ? 'completed'
        : stopReason === 'interrupted' || stopReason === 'timeout'
          ? 'interrupted'
          : stopReason === ''
            ? 'sleeping'
            : 'failed';
  } else if (str(agent, 'event') === 'waiting-user') {
    status = 'waiting_user';
  } else {
    const rawStatus = str(agent, 'status', 'running');
    status = rawStatus === 'working' ? 'running' : rawStatus;
  }
  const existing = allTasks(state).find(card => card.taskId === taskId);
  const card: TaskCard = existing
    ? {
        ...existing,
        status,
        capability: strOrNull(agent, 'capability') ?? existing.capability,
        capabilityApp: strOrNull(agent, 'capabilityApp') ?? existing.capabilityApp,
      }
    : {
        taskId,
        sessionId: strOrNull(agent, 'sessionId'),
        subAgentId: int(agent, 'subAgentId'),
        subAgentName: str(agent, 'name', '子代理'),
        classId: int(agent, 'classId'),
        className: str(agent, 'className'),
        task: str(agent, 'task', `任务 #${taskId}`),
        title: str(agent, 'title') || undefined,
        status,
        capability: strOrNull(agent, 'capability'),
        capabilityApp: strOrNull(agent, 'capabilityApp'),
      };
  return upsertTaskCard(state, card);
}

function applySubagentReport(state: ChatState, event: ChatEvent): ChatState {
  const taskId = event.taskId ?? event.taskReport?.taskId ?? null;
  const report = event.taskReport;
  const status =
    report?.status === 'failed'
      ? 'failed'
      : report?.status === 'interrupted'
        ? 'interrupted'
        : 'completed';
  let next = taskId != null ? applyTaskStatus(state, taskId, status) : state;
  if (taskId != null && !allTasks(next).some(card => card.taskId === taskId)) {
    next = upsertTaskCard(next, {
      taskId,
      sessionId: null,
      subAgentId: 0,
      subAgentName: report?.subAgentName || '子代理',
      classId: 0,
      className: '',
      task: report?.task || `任务 #${taskId}`,
      title: report?.shortTitle || undefined,
      status,
      capability: null,
      capabilityApp: null,
    });
  }
  const attach = (entry: AssistantEntry): AssistantEntry => {
    const reports = report
      ? [...entry.taskReports.filter(item => item.taskId !== report.taskId), report]
      : entry.taskReports;
    return {
      ...entry,
      text: report ? entry.text : entry.text || event.summary || '',
      taskReports: reports,
      presented: event.files?.length ? [...entry.presented, ...event.files] : entry.presented,
    };
  };
  const live = lastLive(next);
  if (live) {
    return {
      ...next,
      entries: next.entries.map(entry => (entry.id === live.id ? attach(entry) : entry)),
    };
  }
  const last = next.entries[next.entries.length - 1];
  if (last?.kind === 'assistant' && isReportOnlyAssistant(last)) {
    return {
      ...next,
      entries: [...next.entries.slice(0, -1), attach(last)],
    };
  }
  return {
    ...next,
    entries: [
      ...next.entries,
      attach(
        makeAssistant({
          id: `report-${taskId ?? Date.now()}`,
          timestamp: Date.now(),
          finalized: true,
          stopReason: 'stop',
        }),
      ),
    ],
  };
}

export function reduceChatEvent(
  state: ChatState,
  event: ChatEvent,
  now: number = Date.now(),
): ChatState {
  switch (event.type) {
    case 'user':
      return applyUserEvent(state, event, now);
    case 'live-snapshot':
      return applyLiveSnapshot(state, event, now);
    case 'turn-start': {
      const live = lastLive(state);
      let nextEntries = state.entries;
      if (live) {
        const liveIndex = state.entries.findIndex(e => e.id === live.id);
        const hasUserAfter =
          liveIndex >= 0 &&
          state.entries.slice(liveIndex + 1).some(e => e.kind === 'user');
        if (hasUserAfter) {
          nextEntries = state.entries.map(entry =>
            entry.id === live.id && entry.kind === 'assistant'
              ? { ...entry, live: false, finalized: true, thinkingRunning: false }
              : entry,
          );
        }
      }
      return withLive(
        {
          ...state,
          entries: nextEntries,
          busy: true,
          approvals: [],
          questions: [],
          planReviews: [],
          notice: null,
        },
        entry => ({
          ...entry,
          live: true,
          finalized: false,
          retryText: null,
        }),
        now,
      );
    }
    case 'step-start':
      return state;
    case 'retry':
      return withLive(
        state,
        entry => ({
          ...entry,
          retryText: `第 ${int(event.raw, 'attempt')}/${int(event.raw, 'max_attempts')} 次重试：${str(event.raw, 'reason')}`,
        }),
        now,
      );
    case 'thinking-start':
      return withLive(state, entry => ({ ...entry, thinkingRunning: true }), now);
    case 'thinking-delta':
      return withLive(
        state,
        entry => ({ ...entry, thinking: entry.thinking + event.delta, thinkingRunning: true }),
        now,
      );
    case 'thinking-end':
      return withLive(state, entry => ({ ...entry, thinkingRunning: false }), now);
    case 'text-delta':
      return withLive(state, entry => ({ ...entry, text: entry.text + event.delta }), now);
    case 'tool-start':
      return withLive(
        state,
        entry => {
          const existing = entry.tools.some(t => t.id === event.toolCallId);
          const tools = existing
            ? entry.tools.map(t =>
                t.id === event.toolCallId
                  ? { ...t, name: event.toolName, args: event.args, running: true }
                  : t,
              )
            : [
                ...entry.tools,
                {
                  id: event.toolCallId || `tool-${entry.tools.length}`,
                  name: event.toolName,
                  title: null,
                  args: event.args,
                  content: '',
                  isError: false,
                  running: true,
                  todos: [],
                },
              ];
          return { ...entry, tools };
        },
        now,
      );
    case 'tool-update':
      return withLive(
        state,
        entry => ({
          ...entry,
          tools: entry.tools.map(t =>
            t.id === event.toolCallId
              ? {
                  ...t,
                  name: event.toolName || t.name,
                  content:
                    event.delta ||
                    str(event.raw, 'text') ||
                    t.content,
                  args:
                    Object.keys(event.args).length > 0 ? event.args : t.args,
                }
              : t,
          ),
        }),
        now,
      );
    case 'tool-end':
      return applyToolEnd(state, event);
    case 'context': {
      const pressure = computePressure(event.raw);
      const cw =
        event.raw.context_window != null && typeof event.raw.context_window === 'number'
          ? Math.trunc(event.raw.context_window)
          : state.contextWindow;
      return {
        ...state,
        pressureTokens: pressure ?? state.pressureTokens,
        contextWindow: cw,
      };
    }
    case 'approval-ask': {
      const next: ApprovalAsk = {
        requestId: event.requestId,
        toolName: event.toolName,
        permissions: event.permissions,
        justification: event.justification,
        command: event.command,
        rememberable: event.rememberable,
      };
      return {
        ...state,
        approvals: [
          ...state.approvals.filter(a => a.requestId !== event.requestId),
          next,
        ],
        busy: true,
      };
    }
    case 'approval-dismiss':
      return {
        ...state,
        approvals: state.approvals.filter(a => a.requestId !== event.requestId),
      };
    case 'question-ask': {
      const question: QuestionAsk = {
        requestId: event.requestId,
        questions: event.questions.map((q, i) =>
          q.id ? q : { ...q, id: `q${i + 1}` },
        ),
      };
      return {
        ...state,
        questions: [
          ...state.questions.filter(q => q.requestId !== event.requestId),
          question,
        ],
        busy: true,
      };
    }
    case 'plan-review-ask': {
      const review: PlanReviewAsk = {
        requestId: event.requestId,
        plan: event.plan,
        title: event.title,
        path: event.path,
      };
      return {
        ...state,
        planReviews: [
          ...state.planReviews.filter(r => r.requestId !== event.requestId),
          review,
        ],
        busy: true,
      };
    }
    case 'mode':
      return {
        ...state,
        planModeActive: event.active,
        planModePending: event.pending,
      };
    case 'todo':
      return {
        ...state,
        todos: event.todos,
        entries: updateLatestAssistant(state.entries, a => {
          let idx = -1;
          for (let i = a.tools.length - 1; i >= 0; i--) {
            if (a.tools[i].name === 'todo_write') {
              idx = i;
              break;
            }
          }
          if (idx < 0) return a;
          return {
            ...a,
            tools: a.tools.map((t, i) => (i === idx ? { ...t, todos: event.todos } : t)),
          };
        }),
      };
    case 'subagent':
      return applySubagentEvent(state, event, false);
    case 'subagent-settled':
      return applySubagentEvent(state, event, true);
    case 'subagent-summary':
      return applyTaskStatus(
        state,
        event.agent ? parseAgentTaskId(event.agent) : null,
        'completed',
      );
    case 'subagent-report':
      return applySubagentReport(state, event);
    case 'schedule-created':
      if (event.schedule) {
        const schedule = event.schedule;
        return {
          ...state,
          schedules: mergeSchedules(state.schedules, [schedule]),
          entries: [
            ...state.entries,
            makeAssistant({
              id: `schedule-${schedule.id}-${now}`,
              timestamp: now,
              cards: [schedule],
              finalized: true,
            }),
          ],
        };
      }
      return state;
    case 'schedule-trigger': {
      const schedule =
        event.schedule ??
        ({
          id: `reminder-${now}`,
          title: '提醒',
          prompt: '',
          rrule: '',
          target: '',
          frequency: '已触发',
          timeZone: '',
          createdAt: now,
          updatedAt: now,
          nextAt: null,
          lastFiredAt: null,
          lastOccurrenceAt: null,
        } satisfies ScheduleRecord);
      const closed = state.entries.map(entry =>
        entry.kind === 'assistant' &&
        entry.live &&
        (entry.text.trim() || entry.tools.length > 0)
          ? { ...entry, live: false, finalized: true }
          : entry,
      );
      return {
        ...state,
        schedules: mergeSchedules(state.schedules, [schedule]),
        entries: [
          ...closed,
          {
            kind: 'reminder',
            id: `reminder-${schedule.id}-${event.occurrenceAt ?? now}`,
            schedule,
            occurrenceAt: event.occurrenceAt,
            prompt: schedule.prompt,
          },
        ],
      };
    }
    case 'error': {
      const logPath = strOrNull(event.raw, 'log_path');
      const message = logPath ? `${event.message}\n${logPath}` : event.message;
      return {
        ...state,
        busy: false,
        entries: updateLatestAssistant(state.entries, entry => ({
          ...entry,
          error: message,
          live: false,
          finalized: true,
        })),
      };
    }
    case 'done': {
      const entries = state.entries
        .map(entry => {
          if (entry.kind !== 'assistant' || !entry.live) return entry;
          const produced = entry.text.trim().length > 0 || entry.tools.length > 0;
          const aborted = Boolean(entry.error?.toLowerCase().includes('abort'));
          const duration =
            typeof event.raw.duration_ms === 'number'
              ? Math.trunc(event.raw.duration_ms)
              : Math.max(1, now - entry.timestamp);
          const settled: AssistantEntry = {
            ...entry,
            live: false,
            finalized: true,
            thinkingRunning: false,
            durationMs: duration,
            stopReason: aborted ? 'aborted' : produced || entry.error == null ? 'stop' : 'error',
          };
          return produced || entry.error != null ? settled : null;
        })
        .filter((entry): entry is ChatEntry => entry !== null);
      const pressure = computePressure(event.raw);
      const cw =
        event.raw.context_window != null && typeof event.raw.context_window === 'number'
          ? Math.trunc(event.raw.context_window)
          : state.contextWindow;
      return {
        ...state,
        entries,
        busy: false,
        approvals: [],
        questions: [],
        planReviews: [],
        pressureTokens: pressure ?? state.pressureTokens,
        contextWindow: cw,
      };
    }
    case 'compaction-start':
      if (state.entries.some(e => e.kind === 'compact' && e.live)) return state;
      return {
        ...state,
        entries: [
          ...state.entries,
          {
            kind: 'compact',
            id: `compact-${state.streamGeneration}-${now}`,
            timestamp: now,
            count: 0,
            summary: '',
            live: true,
          },
        ],
        busy: true,
      };
    case 'compaction-end': {
      const shadowed = int(event.raw, 'shadowed');
      const summary = str(event.raw, 'summary');
      return {
        ...state,
        entries: state.entries
          .map(entry => {
            if (entry.kind !== 'compact' || !entry.live) return entry;
            if (shadowed <= 0 && !summary) return null;
            return { ...entry, live: false, count: shadowed, summary };
          })
          .filter((entry): entry is ChatEntry => entry !== null),
      };
    }
    case 'turn-end':
      return {
        ...state,
        entries: updateLatestAssistant(state.entries, entry =>
          entry.live ? { ...entry, thinkingRunning: false } : entry,
        ),
      };
    case 'job': {
      const job = obj(event.raw, 'job');
      if (!job) return state;
      const label = str(job, 'label') || str(job, 'kind', '后台任务');
      const step: ToolUi = {
        id: str(job, 'jobId', `job-${now}`),
        name: 'job',
        title: label,
        args: {},
        content: str(job, 'output'),
        isError: false,
        running: str(job, 'status') === 'running',
        todos: [],
      };
      return {
        ...state,
        entries: updateLatestAssistant(state.entries, entry => ({
          ...entry,
          tools: [...entry.tools, step],
        })),
      };
    }
    default:
      return state;
  }
}

export function taskStatusLabelKey(status: string): string {
  switch (status) {
    case 'running':
    case 'working':
      return 'chat.stepRunning';
    case 'completed':
    case 'done':
      return 'chat.stepDone';
    case 'failed':
    case 'error':
      return 'chat.stepFailed';
    case 'waiting_user':
      return 'task.waitingAnswer';
    case 'pending':
    case 'sleeping':
      return 'chat.stepPending';
    default:
      return '';
  }
}

/** Helpers used by tests and the task detail view. */
export function latestTodosFromPreview(messages: JsonObject[]): TodoItem[] {
  for (let i = messages.length - 1; i >= 0; i--) {
    const message = messages[i];
    if (str(message, 'role') !== 'assistant') continue;
    const tools = objectArray(message, 'tools');
    for (let j = tools.length - 1; j >= 0; j--) {
      const tool = tools[j];
      if (str(tool, 'name') !== 'todo_write') continue;
      const details = obj(tool, 'details');
      const todos = parseTodos(details);
      if (todos.length) return todos;
    }
  }
  return [];
}

export function previewQuestionSpecs(question: QuestionAsk | null): QuestionSpec[] {
  return question?.questions ?? [];
}

export function questionParseFromJson(o: JsonObject): QuestionAsk {
  return {
    requestId: str(o, 'requestId'),
    questions: objectArray(o, 'questions').map(q => ({
      id: str(q, 'id'),
      question: str(q, 'question'),
      header: strOrNull(q, 'header'),
      options: objectArray(q, 'options').map(option => ({
        label: str(option, 'label'),
        description: strOrNull(option, 'description'),
      })),
      multiSelect: bool(q, 'multi_select'),
    })),
  };
}

export function chatEventFromFrame(frame: { event: string; data: string }): ChatEvent | null {
  if (
    frame.event !== 'message' &&
    frame.event !== '' &&
    frame.event !== 'chat-event'
  ) {
    return null;
  }
  if (!frame.data) return null;
  try {
    const parsed = JSON.parse(frame.data);
    if (!parsed || typeof parsed !== 'object' || Array.isArray(parsed)) return null;
    const objValue = parsed as JsonObject;
    const type = str(objValue, 'type');
    if (!type) return null;
    // Reuse models parser to avoid drift between SSE and history parsing.
    return parseChatEvent(objValue);
  } catch {
    return null;
  }
}
