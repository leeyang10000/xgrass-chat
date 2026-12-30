import {
  arr,
  bool,
  int,
  intOrNull,
  JsonObject,
  long,
  longOrNull,
  obj,
  objectArray,
  objects,
  str,
  strOrNull,
  strings,
  isObject,
} from './json';

export type ConnectionSource =
  | 'relay'
  | 'account'
  | 'account-lan'
  | 'account-manual'
  | 'lan'
  | 'manual';

export interface SessionRef {
  nodeId: string;
  harnessId: string;
  label: string;
  source: ConnectionSource;
  origin: string;
  generation: number;
  relay: boolean;
  trusted: boolean;
}

export interface ConnectionAttempt {
  attemptId: number;
  sessionEpoch: number;
  harnessId: string | null;
  label: string;
  origin: string;
  source: ConnectionSource;
  relay: boolean;
}

export interface ServerUser {
  id: string;
  email: string;
  createdAt: string;
  role: string;
}

export interface ServerAuth {
  user: ServerUser;
  token: string;
  sessionId: string;
  expiresAt: string;
}

export interface ServerMe {
  user: ServerUser;
  sessionId: string;
  kind: string;
}

export interface HealthResult {
  ok: boolean;
  latencyMs: number;
  error: string | null;
}

export interface ClaimedKey {
  id: string;
  name: string;
  harnessId: string;
  token: string;
  lastSeen: string | null;
  local: boolean;
  harnessName: string | null;
  addedAt: string | null;
  relayStatus: string | null;
  relayEndpoint: string | null;
  relayPolicyEpoch: number;
}

export interface CreatedNodeKey {
  id: string;
  name: string;
  token: string;
}

export interface RelaySession {
  id: string;
  accessToken: string;
  expiresAt: string | null;
  renewAfter: string | null;
}

export interface DeviceInfo {
  id: string;
  platform: string;
  deviceId: string;
  pushProvider: string;
  lastSeen: string | null;
}

export interface NodeMeta {
  harnessId: string;
  protocolVersion: number;
  capabilities: Record<string, boolean>;
  provider: string;
  model: string;
  workdir: string;
  thinking: string;
  permission: string;
  schedules: number;
  raw: JsonObject;
}

export interface AttachmentRef {
  name: string;
  path: string;
  size: number | null;
  previewUrl: string | null;
}

export interface PendingAttachment {
  name: string;
  bytes: Uint8Array;
  mime: string | null;
  uri: string | null;
  size: number;
}

export interface ReminderRef {
  scheduleId: string | null;
  title: string | null;
  occurrenceAt: number | null;
  prompt: string | null;
}

export interface ScheduleRecord {
  id: string;
  title: string;
  prompt: string;
  rrule: string;
  target: string;
  frequency: string;
  timeZone: string;
  createdAt: number;
  updatedAt: number;
  nextAt: number | null;
  lastFiredAt: number | null;
  lastOccurrenceAt: number | null;
  paused?: boolean;
}

export function scheduleFromJson(o: JsonObject): ScheduleRecord {
  return {
    id: str(o, 'id'),
    title: str(o, 'title'),
    prompt: str(o, 'prompt'),
    rrule: str(o, 'rrule'),
    target: str(o, 'target'),
    frequency: str(o, 'frequency'),
    timeZone: str(o, 'timeZone'),
    createdAt: long(o, 'createdAt'),
    updatedAt: long(o, 'updatedAt'),
    nextAt: longOrNull(o, 'nextAt'),
    lastFiredAt: longOrNull(o, 'lastFiredAt'),
    lastOccurrenceAt: longOrNull(o, 'lastOccurrenceAt'),
    paused: bool(o, 'paused'),
  };
}

export interface TodoItem {
  id: string;
  content: string;
  status: string;
}

export interface QuestionOption {
  label: string;
  description: string | null;
}

export interface QuestionSpec {
  id: string;
  question: string;
  header: string | null;
  options: QuestionOption[];
  multiSelect: boolean;
}

export function questionSpecFromJson(o: JsonObject): QuestionSpec {
  return {
    id: str(o, 'id'),
    question: str(o, 'question'),
    header: strOrNull(o, 'header'),
    options: objectArray(o, 'options').map(option => ({
      label: str(option, 'label'),
      description: strOrNull(option, 'description'),
    })),
    multiSelect: bool(o, 'multi_select'),
  };
}

export interface QuestionAnswer {
  id: string;
  selected: string[];
}

export interface ApprovalAsk {
  requestId: string;
  toolName: string;
  permissions: string;
  justification: string;
  command: string | null;
  rememberable: boolean;
}

export interface QuestionAsk {
  requestId: string;
  questions: QuestionSpec[];
}

export interface PlanReviewAsk {
  requestId: string;
  plan: string;
  title: string;
  path: string | null;
}

export interface PlanCard {
  id: string;
  title: string;
  path: string | null;
  plan: string | null;
}

export interface TaskCard {
  taskId: number;
  sessionId: string | null;
  subAgentId: number;
  subAgentName: string;
  classId: number;
  className: string;
  task: string;
  title?: string;
  status: string;
  capability: string | null;
  capabilityApp: string | null;
}

export function taskCardFromJson(o: JsonObject): TaskCard {
  return {
    taskId: int(o, 'taskId', int(o, 'task_id')),
    sessionId: strOrNull(o, 'sessionId') ?? strOrNull(o, 'session_id'),
    subAgentId: int(o, 'subAgentId', int(o, 'sub_agent_id')),
    subAgentName: str(o, 'subAgentName', str(o, 'sub_agent_name')),
    classId: int(o, 'classId', int(o, 'class_id')),
    className: str(o, 'className', str(o, 'class_name')),
    task: str(o, 'task'),
    title: str(o, 'title') || undefined,
    status: str(o, 'status', 'pending'),
    capability: strOrNull(o, 'capability'),
    capabilityApp: strOrNull(o, 'capabilityApp'),
  };
}

export interface TaskReportCard {
  taskId: number;
  subAgentName: string;
  task: string;
  shortTitle?: string | null;
  title: string | null;
  summary: string;
  status: string;
}

export function taskReportFromJson(o: JsonObject): TaskReportCard {
  return {
    taskId: int(o, 'taskId', int(o, 'task_id')),
    subAgentName: str(o, 'subAgentName'),
    task: str(o, 'task'),
    shortTitle: strOrNull(o, 'shortTitle'),
    title: strOrNull(o, 'title'),
    summary: str(o, 'summary'),
    status: str(o, 'status', 'completed'),
  };
}

export interface PresentedFile {
  path: string;
  description: string | null;
}

export interface ChatEvent {
  type: string;
  id: string;
  text: string;
  delta: string;
  toolCallId: string;
  toolName: string;
  args: JsonObject;
  content: string;
  isError: boolean;
  details: JsonObject | null;
  requestId: string;
  permissions: string;
  justification: string;
  command: string | null;
  rememberable: boolean;
  questions: QuestionSpec[];
  plan: string;
  title: string;
  path: string | null;
  active: boolean;
  pending: boolean;
  todos: TodoItem[];
  schedule: ScheduleRecord | null;
  occurrenceAt: number | null;
  taskId: number | null;
  taskReport: TaskReportCard | null;
  files: PresentedFile[];
  summary: string;
  agent: JsonObject | null;
  message: string;
  turn: number | null;
  snapshot: JsonObject | null;
  raw: JsonObject;
}

export function parseChatEvent(raw: JsonObject): ChatEvent | null {
  const type = str(raw, 'type');
  if (!type) return null;
  return {
    type,
    id: str(raw, 'id'),
    text: str(raw, 'text'),
    delta: str(raw, 'delta'),
    toolCallId: str(raw, 'tool_call_id'),
    toolName: str(raw, 'tool_name'),
    args: obj(raw, 'args') ?? {},
    content: str(raw, 'content'),
    isError: bool(raw, 'is_error'),
    details: obj(raw, 'details'),
    requestId: str(raw, 'request_id'),
    permissions: str(raw, 'permissions'),
    justification: str(raw, 'justification'),
    command: strOrNull(raw, 'command'),
    rememberable: bool(raw, 'rememberable'),
    questions: objectArray(raw, 'questions').map(questionSpecFromJson),
    plan: str(raw, 'plan'),
    title: str(raw, 'title'),
    path: strOrNull(raw, 'path'),
    active: bool(raw, 'active'),
    pending: bool(raw, 'pending'),
    todos: objectArray(raw, 'todos').map(t => ({
      id: str(t, 'id'),
      content: str(t, 'content'),
      status: str(t, 'status', 'pending'),
    })),
    schedule: obj(raw, 'schedule') ? scheduleFromJson(obj(raw, 'schedule')!) : null,
    occurrenceAt: longOrNull(raw, 'occurrence_at'),
    taskId: intOrNull(raw, 'task_id'),
    taskReport: obj(raw, 'task_report')
      ? taskReportFromJson(obj(raw, 'task_report')!)
      : null,
    files: objectArray(raw, 'files').map(f => ({
      path: str(f, 'path'),
      description: strOrNull(f, 'description'),
    })),
    summary: str(raw, 'summary'),
    agent: obj(raw, 'agent'),
    message: str(raw, 'message'),
    turn: intOrNull(raw, 'turn'),
    snapshot: type === 'live-snapshot' ? raw : null,
    raw,
  };
}

export interface HistoryPayload {
  messages: JsonObject[];
  schedules: ScheduleRecord[];
  hasMore: boolean;
  beforeSeq: number | null;
  raw: JsonObject;
}

export function historyFromJson(o: JsonObject): HistoryPayload {
  return {
    messages: objectArray(o, 'messages'),
    schedules: objectArray(o, 'schedules').map(scheduleFromJson),
    hasMore: bool(o, 'hasMore'),
    beforeSeq: intOrNull(o, 'beforeSeq'),
    raw: o,
  };
}

export interface TaskPreviewPayload {
  taskId: number;
  taskText: string;
  status: string;
  createdAt: string;
  updatedAt: string;
  subAgentName: string;
  classId: number;
  className: string;
  classDescription: string;
  messages: JsonObject[];
  summary: string | null;
  summaryTitle: string | null;
  summaryFiles: PresentedFile[];
  pendingQuestion: QuestionAsk | null;
  raw: JsonObject;
}

export function taskPreviewFromJson(o: JsonObject): TaskPreviewPayload {
  const task = obj(o, 'task') ?? {};
  const subAgent = obj(o, 'subAgent') ?? {};
  const clazz = obj(o, 'class') ?? {};
  const summaryObj = obj(o, 'summary');
  const pending = obj(o, 'pendingQuestion');
  return {
    taskId: int(task, 'id'),
    taskText: str(task, 'task'),
    status: str(task, 'status'),
    createdAt: str(task, 'createdAt'),
    updatedAt: str(task, 'updatedAt'),
    subAgentName: str(subAgent, 'name'),
    classId: int(task, 'classId'),
    className: str(clazz, 'name'),
    classDescription: str(clazz, 'description'),
    messages: objectArray(o, 'messages'),
    summary: summaryObj ? strOrNull(summaryObj, 'summary') : null,
    summaryTitle: summaryObj ? strOrNull(summaryObj, 'title') : null,
    summaryFiles: summaryObj
      ? objectArray(summaryObj, 'files').map(f => ({
          path: str(f, 'path'),
          description: strOrNull(f, 'description'),
        }))
      : [],
    pendingQuestion: pending
      ? {
          requestId: str(pending, 'requestId'),
          questions: objectArray(pending, 'questions').map(questionSpecFromJson),
        }
      : null,
    raw: o,
  };
}

export interface ReasoningEffortView {
  id: string;
  name: string;
  wire: string | null;
}

export interface ModelReasoning {
  efforts: ReasoningEffortView[];
  defaultEffort: string | null;
}

export interface ProviderModel {
  id: string;
  name: string;
  contextWindow: number | null;
  detectedContextWindow: number | null;
  reasoningEfforts: unknown;
}

export function providerModelFromJson(o: JsonObject): ProviderModel {
  return {
    id: str(o, 'id'),
    name: str(o, 'name', str(o, 'id')),
    contextWindow: intOrNull(o, 'contextWindow'),
    detectedContextWindow: intOrNull(o, 'detectedContextWindow'),
    reasoningEfforts: o.reasoningEfforts ?? null,
  };
}

export function providerModelToJson(m: ProviderModel): JsonObject {
  const out: JsonObject = { id: m.id };
  if (m.name && m.name !== m.id) out.name = m.name;
  if (m.contextWindow != null) out.contextWindow = m.contextWindow;
  if (m.reasoningEfforts != null) out.reasoningEfforts = m.reasoningEfforts;
  return out;
}

export interface ProviderView {
  id: string;
  displayName: string;
  baseUrl: string;
  models: ProviderModel[];
  source: string;
  hasApiKey: boolean;
  ready: boolean;
  env: string[];
  baseUrlEnv: string[];
  retryMode: string | null;
}

export interface ProvidersPayload {
  providers: ProviderView[];
  activeProvider: string | null;
  activeModel: string | null;
  workerModels: unknown[];
  thinking: string;
  reasoning: ModelReasoning | null;
  raw: JsonObject;
}

export function providersFromJson(o: JsonObject): ProvidersPayload {
  const reasoningObj = obj(o, 'reasoning');
  return {
    providers: objectArray(o, 'providers').map(p => ({
      id: str(p, 'id'),
      displayName: str(p, 'displayName', str(p, 'id')),
      baseUrl: str(p, 'baseUrl'),
      models: objectArray(p, 'models').map(providerModelFromJson),
      source: str(p, 'source', 'custom'),
      hasApiKey: bool(p, 'hasApiKey'),
      ready: bool(p, 'ready'),
      env: strings(p, 'env'),
      baseUrlEnv: strings(p, 'baseUrlEnv'),
      retryMode: strOrNull(p, 'retryMode'),
    })),
    activeProvider: strOrNull(o, 'activeProvider'),
    activeModel: strOrNull(o, 'activeModel'),
    workerModels: arr(o, 'workerModels'),
    thinking: str(o, 'thinking'),
    reasoning: reasoningObj
      ? {
          efforts: objectArray(reasoningObj, 'efforts').map(e => ({
            id: str(e, 'id'),
            name: str(e, 'name', str(e, 'id')),
            wire: strOrNull(e, 'wire'),
          })),
          defaultEffort: strOrNull(reasoningObj, 'defaultEffort'),
        }
      : null,
    raw: o,
  };
}

export interface WorkspaceEntry {
  path: string;
  kind: string;
}

export interface LanCandidate {
  harnessId: string;
  name: string;
  version: string;
  origin: string;
  host: string;
  port: number;
  discoveredAt: number;
}

export interface NodeRoute {
  scheme: string;
  host: string;
  port: number;
  manual: boolean;
}

export function nodeRouteOrigin(route: NodeRoute): string {
  const defaultPort = route.scheme === 'https' ? 443 : 80;
  return `${route.scheme}://${route.host}${route.port === defaultPort ? '' : `:${route.port}`}`;
}

export interface LanBinding {
  harnessId: string;
  name: string;
  host: string;
  port: number;
  certPem: string | null;
  token: string | null;
  needsReentry: boolean;
  scheme: string;
  credentialVersion: number;
  certHost: string | null;
  routes: NodeRoute[];
}

export interface ManualNode {
  id: string;
  name: string;
  origin: string;
  token: string;
}

export interface AppDiagnostic {
  level?: string;
  message: string;
  code?: string;
}

export interface AppSummary {
  key: string;
  id: string;
  name: string;
  i18n: Record<string, { name?: string | null; description?: string | null }>;
  description: string;
  version: string;
  channel: string;
  taskId: number | null;
  status: string;
  error: string | null;
  diagnostics: AppDiagnostic[];
  uiType: string;
  services: unknown[];
  mcpServers: unknown[];
  skills: unknown[];
  path: string;
  builtin: boolean;
  multiInstance: boolean;
  platforms: string[];
  category: string;
  launchUrl: string | null;
  disabledReason: string | null;
  raw: JsonObject;
}

export function localizedAppName(app: AppSummary, locale: string): string {
  const text = app.i18n?.[locale]?.name?.trim();
  return text || app.name || app.key;
}

export function localizedAppDescription(app: AppSummary, locale: string): string {
  const text = app.i18n?.[locale]?.description?.trim();
  return text || app.description;
}

export interface AppListPayload {
  apps: AppSummary[];
  diagnostics: AppDiagnostic[];
  raw: JsonObject;
}

export function appSummaryFromJson(o: JsonObject): AppSummary {
  const diagRaw = Array.isArray(o.diagnostics) ? o.diagnostics : [];
  const diagnostics: AppDiagnostic[] = diagRaw
    .map(item => {
      if (typeof item === 'string') return { message: item };
      if (!isObject(item)) return null;
      return {
        level: strOrNull(item, 'level') ?? undefined,
        message: str(item, 'message', str(item, 'detail', '')),
        code: strOrNull(item, 'code') ?? strOrNull(item, 'path') ?? undefined,
      };
    })
    .filter((item): item is AppDiagnostic => item !== null);
  const i18nRaw = obj(o, 'i18n') ?? {};
  const i18n: Record<string, { name?: string | null; description?: string | null }> = {};
  for (const [locale, value] of Object.entries(i18nRaw)) {
    if (!isObject(value)) continue;
    i18n[locale] = {
      name: strOrNull(value, 'name'),
      description: strOrNull(value, 'description'),
    };
  }
  const key = str(o, 'key');
  return {
    key,
    id: str(o, 'id'),
    name: str(o, 'name', str(o, 'id')),
    i18n,
    description: str(o, 'description'),
    version: str(o, 'version'),
    channel: str(o, 'channel') || (key.startsWith('dev:') ? 'dev' : 'release'),
    taskId: intOrNull(o, 'taskId'),
    status: str(o, 'status', 'stopped'),
    error: strOrNull(o, 'error'),
    diagnostics,
    uiType: str(o, 'uiType', 'static'),
    services: arr(o, 'services'),
    mcpServers: arr(o, 'mcpServers'),
    skills: arr(o, 'skills'),
    path: str(o, 'path'),
    builtin: bool(o, 'builtin'),
    multiInstance: bool(o, 'multiInstance', true),
    platforms: strings(o, 'platforms'),
    category: str(o, 'category', str(o, 'categoryKey', '')),
    launchUrl: strOrNull(o, 'launch_url') ?? strOrNull(o, 'launchUrl'),
    disabledReason:
      strOrNull(o, 'disabledReason') ??
      (bool(o, 'enabled', true) === false ? strOrNull(o, 'disabled_reason') : null),
    raw: o,
  };
}

export interface AppOpenRecord {
  app: AppSummary | null;
  url: string;
  launchUrl: string;
  launchTicket: string | null;
  ticketExpiresAt: string | null;
  raw: JsonObject;
}

export function appOpenFromJson(o: JsonObject): AppOpenRecord {
  const appObj = obj(o, 'app');
  return {
    app: appObj ? appSummaryFromJson(appObj) : null,
    url: str(o, 'url'),
    launchUrl: str(o, 'launch_url'),
    launchTicket: strOrNull(o, 'launch_ticket'),
    ticketExpiresAt: strOrNull(o, 'ticket_expires_at'),
    raw: o,
  };
}

export interface TaskRef {
  nodeId: string;
  generation: number;
  taskId: number;
  focusSeq?: number;
}

export type PreviewSource =
  | {
      kind: 'pending-local';
      id: string;
      displayName: string;
      mime: string | null;
      bytes: Uint8Array;
    }
  | {
      kind: 'node-attachment';
      id: string;
      displayName: string;
      path: string;
      source: 'history' | 'presented' | 'task' | 'plan' | 'markdown' | 'user';
      size: number | null;
      mime: string | null;
    }
  | {
      kind: 'inline-text';
      id: string;
      displayName: string;
      text: string;
      mime: string;
    }
  | {
      kind: 'external-https-image';
      id: string;
      displayName: string;
      url: string;
      size: number | null;
    };

export interface PreviewRequest {
  source: PreviewSource;
  focusSeq?: number;
}

export interface PlatformCapabilities {
  platform: 'android' | 'ios';
  appVersion: string;
  buildNumber: string;
  buildType: 'debug' | 'release';
  applicationId: string;
  serverUrl: string;
  relayWebOrigin: string;
  hasNativeTransport: boolean;
  hasLanDiscovery: boolean;
  hasNotifications: boolean;
  hasVoice: boolean;
  hasRemotePush: boolean;
  hasPdfRenderer: boolean;
  deviceId: string;
  pushProvider: 'fcm' | 'none';
  pushToken: string | null;
}

export type PlatformAdapterLike = {
  capabilities: PlatformCapabilities;
};

export function parseClaimedKey(o: JsonObject): ClaimedKey {
  return {
    id: str(o, 'id'),
    name: str(o, 'name'),
    harnessId: str(o, 'harness_id'),
    token: str(o, 'token'),
    lastSeen: strOrNull(o, 'last_seen'),
    local: bool(o, 'local'),
    harnessName: strOrNull(o, 'harness_name'),
    addedAt: strOrNull(o, 'added_at'),
    relayStatus: strOrNull(o, 'relay_status'),
    relayEndpoint: strOrNull(o, 'relay_endpoint'),
    relayPolicyEpoch: long(o, 'relay_policy_epoch', 0),
  };
}

export function claimDisplayName(key: ClaimedKey): string {
  const harnessName = (key.harnessName ?? '').trim();
  if (harnessName) return harnessName;
  const name = (key.name ?? '').trim();
  return name || 'Xgrass Node';
}

export function parseNodeMeta(payload: JsonObject): NodeMeta {
  const protocol = int(payload, 'protocol_version', -1);
  if (protocol !== 1) {
    throw new Error(`protocol_mismatch:${protocol}`);
  }
  const harnessId = strOrNull(payload, 'harness_id') ?? '';
  if (!harnessId) throw new Error('invalid_meta');
  const capsObj = obj(payload, 'capabilities') ?? {};
  const capabilities: Record<string, boolean> = {};
  for (const [key, value] of Object.entries(capsObj)) {
    capabilities[key] = value === true || value === 'true';
  }
  return {
    harnessId,
    protocolVersion: protocol,
    capabilities,
    provider: str(payload, 'provider'),
    model: str(payload, 'model'),
    workdir: str(payload, 'workdir'),
    thinking: str(payload, 'thinking'),
    permission: str(payload, 'permission'),
    schedules: int(payload, 'schedules'),
    raw: payload,
  };
}

export function isSameNodeMeta(meta: NodeMeta, expectedHarnessId: string | null): boolean {
  return !expectedHarnessId || meta.harnessId === expectedHarnessId;
}

export function parsePendingAttachment(
  input: { name: string; uri?: string | null; mime?: string | null; bytes: Uint8Array },
): PendingAttachment {
  return {
    name: input.name,
    bytes: input.bytes,
    mime: input.mime ?? null,
    uri: input.uri ?? null,
    size: input.bytes.byteLength,
  };
}

export function parseWorkspaceEntries(value: unknown): WorkspaceEntry[] {
  return objects(value).map(item => ({
    path: str(item, 'path'),
    kind: str(item, 'kind', 'file'),
  }));
}

export function deviceInfoFromJson(o: JsonObject): DeviceInfo {
  return {
    id: str(o, 'id', str(o, 'device_id')),
    platform: str(o, 'platform', 'android'),
    deviceId: str(o, 'device_id'),
    pushProvider: str(o, 'push_provider', str(o, 'provider', 'none')),
    lastSeen: strOrNull(o, 'last_seen'),
  };
}

export function parseLanBinding(o: JsonObject): LanBinding | null {
  if (!isObject(o)) return null;
  const host = str(o, 'host');
  const port = int(o, 'port');
  if (!host || port <= 0) return null;
  return {
    harnessId: str(o, 'harnessId'),
    name: str(o, 'name'),
    host,
    port,
    certPem: strOrNull(o, 'certPem'),
    token: strOrNull(o, 'token'),
    needsReentry: bool(o, 'needsReentry'),
    scheme: str(o, 'scheme', 'https').toLowerCase() || 'https',
    credentialVersion: Math.max(1, long(o, 'credentialVersion', 1)),
    certHost: strOrNull(o, 'certHost'),
    routes: objectArray(o, 'routes').map(r => ({
      scheme: str(r, 'scheme', 'https'),
      host: str(r, 'host'),
      port: int(r, 'port'),
      manual: bool(r, 'manual'),
    })),
  };
}

export function nodeKeySortRank(key: ClaimedKey): number {
  if (key.relayEndpoint && key.relayEndpoint.trim()) return 0;
  if (key.relayStatus == null || key.relayStatus === 'ready') return 1;
  if (key.relayStatus === 'connecting') return 2;
  if (key.relayStatus === 'disabled' || key.relayStatus === 'unsupported') return 3;
  return 4;
}
