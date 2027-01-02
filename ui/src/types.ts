export interface SkillInfo {
  name: string;
  description: string;
  path?: string;
  disableModelInvocation?: boolean;
  /** `workspace` skills are editable; `app` skills come from running apps; `builtin` skills ship with the host. */
  source?: "workspace" | "app" | "builtin";
  appKey?: string;
  appName?: string;
}

export interface SkillDiagnostic {
  path: string;
  message: string;
}

/** One env/header pair as the settings list sees it (secrets stay hidden). */
export interface McpKeyValueInfo {
  key: string;
  value?: string;
  hasValue?: boolean;
}

export interface McpServerInfo {
  name: string;
  transport: string;
  enabled: boolean;
  /** `config` servers live in mcp.json; `app` servers come from running apps. */
  source?: "config" | "app";
  appKey?: string;
  appName?: string;
  command?: string | null;
  args?: string[];
  cwd?: string | null;
  env?: McpKeyValueInfo[];
  url?: string | null;
  headers?: McpKeyValueInfo[];
  error?: string | null;
}

export interface McpPayload {
  configPath?: string | null;
  error?: string | null;
  servers?: McpServerInfo[];
  tools?: string[];
}

export interface McpKeyValueInput {
  key: string;
  value?: string;
}

export interface McpServerInput {
  name: string;
  transport: "stdio" | "http" | "sse";
  enabled?: boolean;
  command?: string;
  args?: string[];
  cwd?: string;
  env?: McpKeyValueInput[];
  url?: string;
  headers?: McpKeyValueInput[];
}

export interface PlanModeState {
  active: boolean;
  pending: boolean;
}

/** Install channel of an app; `dev:{taskId}:{id}` lives under its task. */
export type AppChannel = "dev" | "release";

export type AppStatus = "stopped" | "running" | "error" | "uninstalled";

export type AppPlatform = "windows" | "macos" | "linux";

export interface AppHardware {
  arch?: string[];
  minMemoryMb?: number;
  description?: string;
}

/** One installed app as `apps_list` and app events describe it. */
export interface AppSummary {
  key: string;
  id: string;
  name: string;
  version: string;
  description: string;
  /** Optional per-locale display name/description from app.json. */
  i18n?: Record<
    string,
    { name?: string | null; description?: string | null }
  > | null;
  icon?: string | null;
  /**
   * Opaque logo revision (`[A-Za-z0-9._-]`, <= 64). Present only when the host
   * verified a package logo; the PNG is served by `GET /api/apps/logo`.
   */
  logo?: string | null;
  category?: string | null;
  channel: AppChannel;
  taskId?: number | null;
  status: AppStatus;
  error?: string | null;
  diagnostics?: string[];
  uiType: string;
  services?: string[];
  mcpServers?: string[];
  skills?: string[];
  path: string;
  /** Seeded bundled app; Launchpad hides uninstall and backend rejects it. */
  builtin?: boolean;
  /** Every Launchpad click opens a fresh instance tab unless false. */
  multiInstance?: boolean;
  /** Host semver requirement declared by app.json (omitted = any). */
  xgrassChatVersionRequirement?: string | null;
  /** Declared supported operating systems (empty = all). */
  platforms?: AppPlatform[];
  /** Optional arch constraint plus display-only hardware notes. */
  hardware?: AppHardware | null;
}

export interface AppDiagnostic {
  path: string;
  key?: string | null;
  message: string;
}

export interface AppListPayload {
  apps: AppSummary[];
  diagnostics: AppDiagnostic[];
}

/** One app-to-lead message shown as an AppMessageCard. */
export interface AppMessageRecord {
  id: string;
  appKey: string;
  appId: string;
  appName: string;
  appIcon?: string | null;
  appChannel: AppChannel;
  appTaskId?: number | null;
  text: string;
  markdown?: string | null;
  metadata?: Record<string, unknown> | null;
  timestamp: number;
}

export interface AppOpenRecord {
  app: AppSummary;
  url: string;
  /** Relative one-time launch page URL on the selected node. */
  launch_url?: string;
  launch_ticket?: string;
  ticket_expires_at?: string;
}

export type AppActivityPhase = "started" | "succeeded" | "failed" | "cancelled";

/** One public worker-tool activity event for an app run generation. */
export interface AppActivityEvent {
  callId: string;
  source: string;
  server: string;
  tool: string;
  phase: AppActivityPhase;
  ts: number;
  /** Allow-listed public detail (for example verified Terminal line range). */
  detail?: Record<string, unknown> | null;
}

export interface AppExportResult {
  key: string;
  fileName: string;
  destination: string;
}

export interface AppExportBytes {
  fileName: string;
  data: string;
}

/** The agent's file-policy mode, persisted in settings. */
export type Permission = "read-only" | "workspace-write" | "danger-full-access";

export interface Meta {
  harness_id?: string;
  protocol_version?: number;
  capabilities?: Record<string, boolean>;
  provider: string;
  model: string;
  workdir: string;
  thinking: string;
  /** The active model's resolved effort menu; empty when it offers none. */
  reasoning?: ModelReasoning | null;
  permission: string;
  schedules: number;
  skills?: SkillInfo[];
  skillDiagnostics?: SkillDiagnostic[];
  mcp?: McpPayload;
  mode?: PlanModeState;
}

export interface SettingsView {
  provider: string;
  model: string;
  baseUrl: string;
  workdir: string;
  thinking: string;
  /** The active model's resolved effort menu; empty when it offers none. */
  reasoning?: ModelReasoning | null;
  permission: string;
  theme?: string | null;
  palette?: string | null;
  locale?: string | null;
  busySend?: string | null;
  /** After `dispatch_task`: `wait` for the reports or `continue` immediately. */
  afterDispatch?: string | null;
  /** How dispatched tasks run: `parallel` (different sub-agents together) or `serial` (one at a time). */
  multiTask?: string | null;
  /** Tasks a crash left unfinished: `stop` (mark interrupted) or `continue`. */
  onCrashTasks?: string | null;
  /** Interrupting a live worker: `stop` (cancel) or `message` (ask it to wrap up). */
  onInterrupt?: string | null;
  /** How attached images reach the model: `tool` (read_image) or `direct` (inline). */
  imageRead?: string | null;
  /** Desktop global screenshot accelerator, e.g. `Control+Alt+Shift+A`. */
  screenshotShortcut?: string | null;
  fontSize?: string | number | null;
  /** Work-details presentation: compact / standard / detailed / verbose. */
  transcriptView?: string | null;
  /** When a completed turn folds its process: completion / next-input. */
  collapseTiming?: string | null;
  /** Replies kept visible in a folded turn: all / final. */
  foldedReplies?: string | null;
  /** Whether code blocks start collapsed; absent means true. */
  codeBlockCollapsed?: boolean;
  /** Desktop file preview: `tab` (default) or `dialog`. Mobile ignores this. */
  previewMode?: string | null;
  /** Where http(s) links open: `app` (Browser tab, default) or `external` (system browser). */
  linkOpen?: string | null;
  /** On-device TTS voice: mili-tts (`suqing`/`linxi`/`luchuan`), `zhima`, or 绿豆 knobs. */
  ttsVoice?: string | null;
  /** Speak assistant replies with on-device TTS when a turn finishes. */
  autoTts?: boolean;
  /** Local Models TTS catalog id, or `off`. */
  autoTtsModel?: string | null;
  /** Local Models ASR catalog id, or `off`. */
  autoAsrModel?: string | null;
  /** Send the composer draft when voice input stops. */
  autoAsrSend?: boolean;
  /** Lift local thinking length/time caps; absent means true. Repetition still stops. */
  allowUnlimitedThinking?: boolean;
  /** Chat-model context ceiling in K tokens; the effective window is the smaller of this and the model's. */
  contextSizeK?: number;
  /** Worker-model context ceiling in K tokens; unset inherits `contextSizeK`. */
  workerContextSizeK?: number;
  /** AppPane width split ratio (0.25–0.75); absent means 0.5. */
  appSplitRatio?: number | null;
  /** Worker routes the lead may dispatch with; empty means the chat model only. */
  workerModels?: WorkerModelRef[];
  webSearchProvider?: string | null;
  webSearchMode?: string | null;
  webSearchHasKey: boolean;
  /** Worker-only per-task browser. */
  browserEnabled?: boolean;
  browserHeadless?: boolean;
  browserExecutablePath?: string | null;
  browserPersistLogin?: boolean;
  /** Browser consent policy: always (default) or ask. */
  browserAutoApprove?: "always" | "ask";
  /** Browser origins remembered by "Always allow". */
  browserAlwaysAllowOrigins?: string[];
  /** True while any worker task or worker tab holds the browser profile. */
  browserProfileBusy?: boolean;
  /** True when saved path/headless differs from an already running engine. */
  browserRestartRequired?: boolean;
  browserStatus?: {
    state: string;
    ready: boolean;
    reason?: string | null;
    executablePath?: string | null;
    source?: string | null;
    brand?: string | null;
    channel?: string | null;
    headless?: boolean;
    displayAvailable?: boolean;
    headlessNote?: string | null;
    candidates?: Array<{
      source: string;
      path: string;
      available: boolean;
      reason?: string | null;
    }>;
    enabled?: boolean;
    running?: boolean;
    instances?: string[];
    activeTasks?: number;
    userTabs?: number;
    workerTabs?: number;
    busy?: boolean;
    persistLogin?: boolean;
    restartRequired?: boolean;
  } | null;
  /** Worker-only desktop control (CUA). */
  cuaEnabled?: boolean;
  cuaAllowSystemInput?: boolean;
  /** Desktop consent policy: ask (default) or always. */
  cuaAutoApprove?: "always" | "ask";
  /** Applications remembered by "Always allow". */
  cuaAlwaysAllowApps?: string[];
  /** Show the live desktop preview (default true while CUA is enabled). */
  cuaShowPreview?: boolean;
  /** Show native operation animations; off keeps static window/pointer marks. */
  cuaShowAnimations?: boolean;
  cuaStatus?: {
    state: string;
    ready: boolean;
    version?: string | null;
    platform?: string;
    reason?: string | null;
    notes?: string[];
  } | null;
  /** Session-only list of applications the user allowed this run. */
  cuaAllowedApps?: string[];
  /** Saved outbound proxy; empty means direct. */
  httpProxy?: string | null;
  hasApiKey: boolean;
}

export interface SettingsInput {
  workdir?: string;
  thinking?: string;
  /** Clear the saved effort so the model's default applies. */
  thinkingClear?: boolean;
  permission?: string;
  webSearchProvider?: string;
  webSearchMode?: string;
  webSearchApiKey?: string;
  webSearchClearKey?: boolean;
  browserEnabled?: boolean;
  browserHeadless?: boolean;
  browserExecutablePath?: string;
  browserPersistLogin?: boolean;
  browserAutoApprove?: "always" | "ask";
  cuaEnabled?: boolean;
  cuaAllowSystemInput?: boolean;
  cuaAutoApprove?: "always" | "ask";
  cuaShowPreview?: boolean;
  cuaShowAnimations?: boolean;
  /** Empty clears the saved proxy and reconnects directly. */
  httpProxy?: string;
  /** Chat-model context ceiling in K tokens (8–1024, step 1). */
  contextSizeK?: number;
  /** Worker-model context ceiling in K tokens (8–1024, step 1). */
  workerContextSizeK?: number;
}

export type ProviderSource = "builtin" | "catalog" | "custom";

/**
 * A model's reasoning-level declaration: absent inherits the catalog, `false`
 * turns reasoning off, and a dict lists the picker ids with the string each
 * sends. `off` may be `null`, which sends nothing.
 */
export type ReasoningEfforts = Record<string, string | null> | false;

export interface ProviderModel {
  id: string;
  name: string;
  reasoningEfforts?: ReasoningEfforts;
  /** User-declared context window in tokens; wins over detected/catalog. */
  contextWindow?: number;
  /** Last probe (or catalog) window; shown in the editor. */
  detectedContextWindow?: number;
}

/** One resolved picker level. */
export interface ReasoningEffortView {
  id: string;
  name: string;
  /** Wire spelling; absent means the id. */
  wire?: string;
}

/** The active model's resolved effort menu. */
export interface ModelReasoning {
  efforts: ReasoningEffortView[];
  defaultEffort?: string;
}

/** A stored provider as the UI sees it: the API key is only a boolean. */
export interface ProviderView {
  id: string;
  displayName: string;
  baseUrl: string;
  models: ProviderModel[];
  source: ProviderSource;
  hasApiKey: boolean;
  /** True when a request can be formed; an API key is optional. */
  ready: boolean;
  env: string[];
  baseUrlEnv: string[];
  retryMode?: string | null;
}

export interface ProviderInput {
  id: string;
  displayName: string;
  baseUrl: string;
  apiKey?: string;
  models: ProviderModel[];
  source?: ProviderSource;
  env?: string[];
  baseUrlEnv?: string[];
  retryMode?: string | null;
}

export type EnvStatus = Record<string, boolean>;

/** One provider/model route the lead may hand to a worker task. */
export interface WorkerModelRef {
  provider: string;
  model: string;
  /** Explicit reasoning level for this route; absent means the model default. */
  thinking?: string;
}

export interface ProvidersPayload {
  providers: ProviderView[];
  activeProvider?: string | null;
  activeModel?: string | null;
  /** Worker routes enabled in Settings; empty means the chat model only. */
  workerModels?: WorkerModelRef[];
  /** The effective effort id, or empty when the model applies its own default. */
  thinking?: string;
  /** The active model's resolved effort menu; empty when it offers none. */
  reasoning?: ModelReasoning | null;
}

export interface AppearanceInput {
  theme?: string;
  palette?: string;
  locale?: string;
  busySend?: string;
  afterDispatch?: string;
  multiTask?: string;
  onCrashTasks?: string;
  onInterrupt?: string;
  imageRead?: string;
  screenshotShortcut?: string;
  fontSize?: number;
  transcriptView?: string;
  collapseTiming?: string;
  foldedReplies?: string;
  codeBlockCollapsed?: boolean;
  allowUnlimitedThinking?: boolean;
  previewMode?: string;
  linkOpen?: string;
  appSplitRatio?: number;
  autoTts?: boolean;
  autoTtsModel?: string;
  autoAsrModel?: string;
  autoAsrSend?: boolean;
}

/** A picked file travelling to the backend (bytes as base64, or a local video path). */
export interface AttachmentInput {
  name: string;
  data: string;
  /** Node-local absolute path. Desktop audio/video are symlinked into uploads. */
  path?: string;
}

/** A workspace path referenced from the composer with `@`. */
export interface WorkspaceMention {
  path: string;
  kind: "file" | "dir";
}

/** One row in the composer's `@` menu. */
export interface WorkspaceEntry {
  path: string;
  kind: "file" | "dir";
}

export interface WorkspaceEntriesPayload {
  entries: WorkspaceEntry[];
}

/** Files referenced by a user message in the transcript. */
export interface AttachmentRef {
  name: string;
  path: string;
  /** On-disk byte count, when the stored block carries it. */
  size?: number;
  /** Object URL for a live preview; absent in reloaded history. */
  previewUrl?: string;
}

/** One directory row from `GET /api/attachment/archive` or JSZip. */
export interface ArchiveEntry {
  name: string;
  size: number;
  compressedSize?: number | null;
  directory: boolean;
  unsafe: boolean;
  symlink?: boolean;
}

export interface ArchiveListing {
  format: string;
  entries: ArchiveEntry[];
  truncated: boolean;
  encrypted: boolean;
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
  /** Absent on records written before pause/resume existed. */
  paused?: boolean;
}

export interface ReminderRef {
  scheduleId?: string | null;
  title?: string | null;
  occurrenceAt?: number | string | null;
  prompt?: string | null;
}

/** One worker `subagent/summary` attached to the round that published it. */
export interface WorkerSummary {
  title?: string;
  summary: string;
  files?: PresentedFile[];
  /** Per-delivery source snapshot. Older logs may omit it. */
  citations?: Citation[];
}

export interface HistoryTool {
  id: string;
  name: string;
  args: Record<string, unknown>;
  content?: string;
  isError?: boolean;
  details?: {
    schedule?: ScheduleRecord;
    schedules?: ScheduleRecord[];
    todos?: TodoItem[];
    subagent?: SubagentTrace;
    /** Task card created by `dispatch_task` / a new `send_subagent` task. */
    taskCard?: TaskCard;
    /** Every card from a batched `dispatch_task` call. */
    taskCards?: TaskCard[];
    /** Plan markdown persisted beside `exit_plan_mode`. */
    title?: string;
    path?: string;
    plan?: string;
    /** Files declared by `present` for this turn. */
    files?: PresentedFile[];
    /** Web sources registered by `web_search` / `web_fetch`. */
    citations?: Citation[];
  } | null;
}

/** Token usage persisted with an assistant message. */
export interface HistoryUsage {
  /** Uncached prompt tokens (already excludes both cache buckets). */
  inputTokens: number;
  outputTokens: number;
  cacheReadTokens?: number;
  cacheWriteTokens?: number;
  totalTokens?: number;
  provider?: string;
  model?: string;
  firstTokenMs?: number;
  decodeMs?: number;
  durationMs?: number;
}

/** Per-turn usage and speed shown under a settled assistant reply. */
export interface AssistantMetrics {
  /** Uncached prompt tokens (already excludes both cache buckets). */
  inputTokens: number;
  outputTokens: number;
  cacheReadTokens?: number;
  cacheWriteTokens?: number;
  /** Billed total: uncached input + cache read + cache write + output. */
  totalTokens?: number;
  /** Route that produced this turn, when it is known. */
  provider?: string;
  model?: string;
  firstTokenMs?: number;
  decodeMs?: number;
}

/** One numbered source cited by an assistant turn (web page or KB page). */
export interface Citation {
  index: number;
  kind: string;
  title?: string;
  url?: string;
  snippet?: string;
  published?: string;
  host?: string;
  /** Human site name shown on the hover card header. */
  siteName?: string;
  /** Result thumbnail shown on the hover card. */
  image?: string;
  /** Knowledge-base document name shown on the chip. */
  filename?: string;
  /** Knowledge-base document id used to open the page reader. */
  docId?: string;
  pageNo?: number;
  /** Section breadcrumb from the document root to the page's section. */
  titlePath?: string[];
}

/** One knowledge-base page returned for the citation reader. */
export interface KbPage {
  filename: string;
  page: number;
  pageCount?: number;
  titlePath?: string[];
  text: string;
}

export type HistoryItem =
  | {
      role: "user";
      text: string;
      timestamp: number;
      attachments?: AttachmentRef[];
      reminder?: ReminderRef | null;
      /** The message was composed with the `/计划` chip. */
      plan?: boolean;
    }
  | {
      role: "job";
      jobId: string;
      jobKind?: string;
      label?: string;
      status?: string;
      output?: string | null;
      timestamp: number;
    }
  | {
      role: "compact";
      timestamp: number;
      count: number;
      summary: string;
    }
  | {
      role: "assistant";
      /** Child-session event seq; used to load one process row. */
      seq?: number;
      text: string;
      thinking: string;
      timestamp: number;
      tools: HistoryTool[];
      /** Collapsed process-row buckets when tool bodies were omitted. */
      process?: ProcessCountBuckets & { pending?: boolean };
      /** Outline `present` cards; tool bodies stay empty until the process row expands. */
      presented?: PresentedFile[];
      /** Sources of a round in a manually created task. */
      citations?: Citation[];
      stopReason: string;
      error?: string | null;
      usage?: HistoryUsage | null;
      /** Completion card from a worker report; never merged into another turn. */
      taskReport?: TaskReportCard | null;
      /** Changed-files summary attached to this turn or worker report. */
      workspaceChanges?: WorkspaceChangesSummary | null;
      /** Worker summary published during this round. */
      workerSummary?: WorkerSummary | null;
      /** App messages attached to this turn (older histories omit the field). */
      appMessages?: AppMessageRecord[] | null;
    };

export interface HistoryPayload {
  messages: HistoryItem[];
  schedules: ScheduleRecord[];
  /** Whole-log footer totals folded from the JSONL replay. */
  stats?: SessionStats | null;
  /** Another older page of conversation rounds can be loaded with `beforeSeq`. */
  hasMore?: boolean;
  /** Seq of the oldest user prompt on this page, passed back to `historyOlder`. */
  beforeSeq?: number | null;
}

/**
 * Session-wide readings for the composer footer. Timing is summed over the
 * steps that reported it; occupancy is the most recent billed prompt sample.
 */
export interface SessionStats {
  turns: number;
  steps: number;
  /** Summed model-call wall time. */
  llmMs: number;
  /** Summed first-token latency over `ttftSteps`. */
  ttftMs: number;
  ttftSteps: number;
  decodeMs: number;
  decodeTokens: number;
  inputTokens: number;
  cacheReadTokens: number;
  cacheWriteTokens: number;
  outputTokens: number;
  /** Billed prompt size of the last call: uncached + cache read + cache write. */
  pressureTokens?: number;
  contextWindow?: number;
  /** Heuristic composition of the last request, last-wins like occupancy. */
  systemTokens?: number;
  toolsTokens?: number;
  messageTokens?: number;
  skillsTokens?: number;
  mcpTokens?: number;
  subagentTokens?: number;
  /** Fold cursor: turn most recently counted, so a step cannot count it twice. */
  lastTurn?: number;
  /** Fold cursor: output of the latest usage note, paired with the timing note. */
  lastOutputTokens?: number;
}

/** One live tool row in the initial SSE `live-snapshot` frame. */
export interface LiveToolSnapshot {
  tool_call_id: string;
  tool_name: string;
  args?: Record<string, unknown>;
  content?: string;
  is_error?: boolean;
  running?: boolean;
  details?: Record<string, unknown> | null;
}

/** One pending approval overlay in the initial SSE `live-snapshot` frame. */
export interface LiveApprovalAskSnapshot {
  request_id: string;
  tool_name: string;
  permissions: string;
  justification: string;
  command?: string | null;
  rememberable?: boolean;
  /** Worker task owning this approval; absent for the lead chat. */
  taskId?: number | null;
}

/** One pending question overlay in the initial SSE `live-snapshot` frame. */
export interface LiveQuestionAskSnapshot {
  request_id: string;
  questions: QuestionSpec[];
}

/** One pending plan review overlay in the initial SSE `live-snapshot` frame. */
export interface LivePlanReviewAskSnapshot {
  request_id: string;
  plan: string;
  title: string;
  path?: string | null;
  /** Worker task owning this plan review; absent for the lead chat. */
  taskId?: number | null;
  subAgentId?: number | null;
}

/**
 * First frame on every `/api/events` connection: the live turn state at the
 * moment of subscribe, followed by every event broadcast after it.
 */
/** One background compaction job state (`compaction-job` event / snapshot). */
export interface CompactionJobView {
  id: string;
  sessionId?: string;
  source: "manual" | "auto" | string;
  trigger?: "idle" | "pressure" | "manual" | string | null;
  status:
    | "queued"
    | "running"
    | "ready"
    | "applied"
    | "no-history"
    | "superseded"
    | "failed"
    | "cancelled"
    | string;
  shadowed?: number;
  pruned?: number;
  /** Checkpoint summary body once the job has a ready/applied result. */
  summary?: string;
  beforeTokens?: number | null;
  afterTokens?: number | null;
  strategy?: string | null;
  error?: string | null;
  createdAt?: number;
  updatedAt?: number;
}

export interface LiveSnapshotEvent {
  type: "live-snapshot";
  busy: boolean;
  turn?: number | null;
  thinking: string;
  text: string;
  tools: LiveToolSnapshot[];
  approvals: LiveApprovalAskSnapshot[];
  questions: LiveQuestionAskSnapshot[];
  plan_reviews: LivePlanReviewAskSnapshot[];
  compaction?: boolean;
  compaction_jobs?: CompactionJobView[];
}

export type ChatEvent =
  | { type: "user"; id: string; text: string; attachments?: AttachmentRef[]; plan?: boolean }
  | LiveSnapshotEvent
  | { type: "thinking-start" }
  | { type: "thinking-delta"; delta: string }
  | { type: "thinking-end" }
  | { type: "text-delta"; delta: string }
  | { type: "tool-start"; tool_call_id: string; tool_name: string; args: Record<string, unknown> }
  | {
      type: "tool-update";
      tool_call_id: string;
      tool_name: string;
      args: Record<string, unknown>;
      text: string;
    }
  | {
      type: "tool-end";
      tool_call_id: string;
      tool_name: string;
      content: string;
      is_error: boolean;
      details?: Record<string, unknown> | null;
    }
  | {
      type: "tool-call-delta";
      tool_call_id: string;
      tool_name: string;
      delta: string;
    }
  | {
      type: "context";
      input_tokens?: number;
      cache_read_tokens?: number;
      cache_write_tokens?: number;
      total_tokens?: number;
      output_tokens?: number;
      provider?: string;
      model?: string;
      first_token_ms?: number;
      decode_ms?: number;
      duration_ms?: number;
      context_window?: number;
      pressure_tokens?: number;
      system_tokens?: number;
      tools_tokens?: number;
      message_tokens?: number;
      skills_tokens?: number;
      mcp_tokens?: number;
      subagent_tokens?: number;
    }
  | {
      type: "context-inject";
      producer: string;
      label: string;
      form: string;
      text: string;
    }
  | {
      type: "approval-ask";
      request_id: string;
      tool_name: string;
      permissions: string;
      justification: string;
      command?: string | null;
      rememberable?: boolean;
      /** Worker task owning this approval; absent for the lead chat. */
      taskId?: number;
    }
  | {
      type: "approval-dismiss";
      request_id: string;
    }
  | {
      type: "question-ask";
      request_id: string;
      questions: QuestionSpec[];
    }
  | {
      type: "plan-review-ask";
      request_id: string;
      plan: string;
      title: string;
      path?: string;
      /** Worker task owning this plan review; absent for the lead chat. */
      taskId?: number;
      subAgentId?: number;
    }
  | { type: "mode"; active: boolean; pending: boolean }
  | { type: "todo"; todos: TodoItem[] }
  | { type: "job"; job: JobView }
  | { type: "subagent"; agent: Record<string, unknown> }
  | { type: "subagent-settled"; agent: Record<string, unknown> }
  | { type: "subagent-summary"; agent: Record<string, unknown> }
  | {
      type: "subagent-report";
      summary: string;
      files: PresentedFile[];
      task_id: number;
      task_report: TaskReportCard;
      workspace_changes?: WorkspaceChangesSummary | null;
      /** Aggregated child token buckets; shaped like a `context` event. */
      usage?: {
        input_tokens?: number;
        cache_read_tokens?: number;
        cache_write_tokens?: number;
        total_tokens?: number;
        output_tokens?: number;
        provider?: string;
        model?: string;
        first_token_ms?: number;
        decode_ms?: number;
      };
      /** Wall-clock duration from task creation to settlement. */
      duration_ms?: number;
    }
  | { type: "mcp-tools-loaded"; server: string; tools: string[] }
  | { type: "turn-start"; turn: number }
  | {
      type: "retry";
      turn: number;
      step: number;
      attempt: number;
      max_attempts: number;
      phase: string;
      reason: string;
    }
  | { type: "step-start"; turn: number; step: number }
  | { type: "compaction-start"; turn: number; step: number }
  | {
      type: "compaction-end";
      turn: number;
      step: number;
      shadowed: number;
      summary: string;
    }
  | { type: "compaction-job"; job: CompactionJobView }
  | { type: "turn-end"; turn: number; duration_ms: number }
  | { type: "app-open"; app: AppOpenRecord; source?: "worker" }
  | { type: "app-list"; apps: AppSummary[] }
  | { type: "app-message"; message: AppMessageRecord }
  | { type: "app-state-changed"; app: AppSummary }
  | { type: "app-activity"; app_key: string; event: AppActivityEvent }
  | { type: "schedule-created"; schedule: ScheduleRecord }
  | { type: "schedule-changed"; schedule: unknown }
  | { type: "schedule-trigger"; schedule: ScheduleRecord; occurrence_at: number }
  | { type: "tts-play"; id: string; voice: string; duration_ms: number }
  | { type: "composer-draft"; text: string }
  | {
      type: "done";
      duration_ms?: number;
      input_tokens?: number;
      cache_read_tokens?: number;
      cache_write_tokens?: number;
      total_tokens?: number;
      output_tokens?: number;
      provider?: string;
      model?: string;
      first_token_ms?: number;
      decode_ms?: number;
      context_window?: number;
      pressure_tokens?: number;
      system_tokens?: number;
      tools_tokens?: number;
      message_tokens?: number;
      skills_tokens?: number;
      mcp_tokens?: number;
      subagent_tokens?: number;
    }
  | { type: "error"; message: string; log_path?: string };

/** One child tool invocation shown under a subagent's delegation card. */
export interface SubagentToolEvent {
  name: string;
  done: boolean;
}

/** Live activity of one delegated child, keyed by its owner-local name. */
export interface SubagentTrace {
  name: string;
  childId?: string;
  status: string;
  text: string;
  tools: SubagentToolEvent[];
  reason?: string;
}

export interface ToolStep {
  kind: "tool";
  id: string;
  name: string;
  /** Human title for rows that do not map to a built-in tool (background jobs). */
  title?: string;
  args: Record<string, unknown>;
  content: string;
  isError: boolean;
  running: boolean;
  details?: Record<string, unknown> | null;
  /** Full checklist from the latest `todo` event for `todo_write`. */
  todos?: TodoItem[];
  /** Delegated child activity for `subagent` / `subagent_fork`. */
  subagent?: SubagentTrace;
  /** Bound `ask_user_question` while the composer overlay is waiting. */
  ask?: QuestionAsk;
}

export interface ThinkingStep {
  kind: "thinking";
  id: string;
  text: string;
  running: boolean;
}

/** A real context injection (for example the 10-minute time context). */
export interface InjectStep {
  kind: "inject";
  id: string;
  producer: string;
  label: string;
  form: string;
  text: string;
}

export type Step = ToolStep | ThinkingStep | InjectStep;

export type TodoStatus = "pending" | "in_progress" | "completed" | "cancelled";

export interface TodoItem {
  id: string;
  content: string;
  status: TodoStatus;
}

export interface JobView {
  jobId: string;
  kind: string;
  label: string;
  status: string;
  cause?: string | null;
  detail?: string | null;
  output?: string | null;
}

/** One pending approval shown as a composer overlay. */
export interface ApprovalAsk {
  requestId: string;
  toolName: string;
  permissions: string;
  justification: string;
  command?: string;
  /** Desktop/browser approvals allow "Always allow"; sandbox does not. */
  rememberable?: boolean;
  /** Worker task owning this approval; omitted for lead/sandbox prompts. */
  taskId?: number;
}

export interface QuestionOption {
  label: string;
  description?: string;
}

/** One question the model wants the user to answer. */
export interface QuestionSpec {
  id: string;
  question: string;
  header?: string;
  options?: QuestionOption[];
  multi_select?: boolean;
}

/** One answered question sent back to the blocked tool call. */
export interface QuestionAnswer {
  id: string;
  selected: string[];
}

/** A pending `ask_user_question` card. */
export interface QuestionAsk {
  requestId: string;
  questions: QuestionSpec[];
}

/** A pending plan review card emitted by `exit_plan_mode`. */
export interface PlanReviewAsk {
  requestId: string;
  plan: string;
  title: string;
  /** Workspace file written under `.xgrass-chat/plans/`. */
  path?: string;
}

/** One persisted plan file shown as a transcript card. */
export interface PlanCard {
  id: string;
  title: string;
  /** Absolute `.md` path; absent in very old transcripts. */
  path?: string;
  /** Embedded markdown, used when the file is no longer available. */
  plan?: string;
}

/** One dispatched sub-agent task shown as a Plan-like transcript card. */
export interface TaskCard {
  taskId: number;
  sessionId?: string | null;
  subAgentId: number;
  subAgentName: string;
  classId: number;
  className: string;
  task: string;
  /** Short card label from `dispatch_task.title`; omitted on older transcripts. */
  title?: string;
  /** `draft` | `pending` | `running` | `waiting_user` | `interrupted` | `completed` | `failed`. */
  status: string;
  /** The worker is using a capability right now (`cua` or `browser`). */
  capability?: "cua" | "browser" | null;
  /** True while a desktop/browser action is in flight. */
  capabilityActive?: boolean;
  /** The application named by the current capability call, when known. */
  capabilityApp?: string | null;
  /** RFC3339 or epoch millis from `task_card.createdAt`. */
  createdAt?: string | number;
}

/** One newest-first page of dispatched tasks for the sidebar. */
export interface TaskListPayload {
  tasks: TaskCard[];
  hasMore: boolean;
  beforeId: number | null;
  total: number;
}

/** Result of `POST /api/tasks/new`; `reused` marks an existing untouched draft. */
export interface NewTaskPayload {
  taskId: number;
  reused: boolean;
  task: TaskCard;
}

/**
 * One completed worker report shown as its own completion card. It carries the
 * dispatch card fields (so `打开` can reuse TaskPreview) plus the worker's
 * summary heading and markdown body.
 */
export interface TaskReportCard {
  taskId: number;
  sessionId?: string | null;
  subAgentId: number;
  subAgentName: string;
  classId?: number;
  className?: string;
  /** The dispatched task text, shown as the card title when no short label exists. */
  task: string;
  /** Dispatch short title, preserved when the worker summary overwrites `title`. */
  shortTitle?: string;
  /** Worker summary heading, when the worker recorded one. */
  title?: string;
  /** Worker summary markdown, rendered inside the card body. */
  summary: string;
  /** Sources the worker gathered while running, so `[n]` renders as chips. */
  citations?: Citation[];
  /** `completed` | `failed` | `interrupted`. */
  status: string;
}

/** One question a worker is currently blocked on. */
export interface TaskPreviewQuestion {
  requestId: string;
  questions: QuestionSpec[];
}

/** On-demand payload for the task overlay. */
export interface TaskPreviewPayload {
  task: {
    id: number;
    classId: number;
    subAgentId: number;
    task: string;
    title?: string;
    status: string;
    sessionId?: string | null;
    createdAt: string;
    updatedAt: string;
  };
  subAgent: {
    id: number;
    classId: number;
    name: string;
    status: string;
    createdAt: string;
    updatedAt: string;
  };
  class: {
    id: number;
    name: string;
    description: string;
    systemPrompt: string;
    mcp: string[];
    tools: string[];
    skills: Array<{ name: string; description: string; content: string }>;
    createdAt: string;
    updatedAt: string;
  };
  messages: HistoryItem[];
  /** Last summary recorded in the child JSONL, if the task already finished. */
  summary?: {
    title?: string;
    summary?: string;
    files?: Array<Record<string, unknown>>;
    citations?: Citation[];
  } | null;
  pendingQuestion?: TaskPreviewQuestion;
  /** Files the Library lists for this task. Older hosts omit it. */
  deliveryCount?: number;
  /** Worker-scoped skill catalog (class + built-in + running app skills). */
  skills?: SkillInfo[];
  /** Worker-owned Plan mode projection. */
  mode?: PlanModeState;
  /** Child-session occupancy for the composer footer. */
  stats?: SessionStats;
}

/** One expanded process row from `GET /api/tasks/{id}/preview?view=turn`. */
export interface TaskPreviewTurnPayload {
  seq: number;
  thinking: string;
  tools: HistoryTool[];
}

/** One file declared by `present`; the turn tail shows it as a card. */
export interface PresentedFile {
  /** Absolute path of the existing file. */
  path: string;
  /** Short user-facing label shown under the file name. */
  description?: string;
  /** Sub-agent task that produced this file, when known. */
  taskId?: number;
}

/** One unified-diff hunk with three context lines. */
export interface WorkspaceDiffHunk {
  oldStart: number;
  oldLines: number;
  newStart: number;
  newLines: number;
  /** Hunk body in order, each line prefixed with `+`, `-`, or a space. */
  lines: string[];
}

/** Embedded before/after comparison for one changed file. */
export interface WorkspaceFileDiff {
  kind: "text" | "binary" | "oversized" | string;
  before?: boolean;
  after?: boolean;
  hunks?: WorkspaceDiffHunk[];
  coarse?: boolean;
}

/** One file changed during an agent turn. */
export interface WorkspaceChangedFile {
  /** Path relative to the working directory, or absolute outside it. */
  path: string;
  /** Sort key and display label, always slash-separated. */
  display: string;
  added: number;
  deleted: number;
  binary?: boolean;
  oversized?: boolean;
  diff?: WorkspaceFileDiff | null;
}

/** Files changed during one turn or merged across a worker task's turns. */
export interface WorkspaceChangesSummary {
  turn: number;
  cwd: string;
  files: WorkspaceChangedFile[];
  total: number;
  added: number;
  deleted: number;
  snapshot?: { before: string; after: string } | null;
}

/** One settled `ask_user_question` result shown inside its process tool row. */
export interface QuestionResult {
  id: string;
  /** Short heading (`header`) when the question declared one. */
  title: string;
  questions: QuestionSpec[];
  answers: QuestionAnswer[];
  /** Every question was left empty, so the card reads `已跳过`. */
  skipped: boolean;
  timestamp: number;
}

export interface UserEntry {
  kind: "user";
  id: string;
  /** Server-assigned harness message id once the `user` event arrived. */
  serverId?: string;
  text: string;
  timestamp: number;
  attachments?: AttachmentRef[];
  queued?: boolean;
  /** Composed with the `/计划` chip; rendered as a chip inside the bubble. */
  plan?: boolean;
}

export interface ReminderEntry {
  kind: "reminder";
  id: string;
  schedule: ScheduleRecord;
  occurrenceAt: number | string;
  prompt?: string;
}

/** One folded context-compaction checkpoint. */
export interface CompactEntry {
  kind: "compact";
  id: string;
  timestamp: number;
  /** Background compaction job id, when this row tracks one job. */
  jobId?: string;
  /** Surface messages the checkpoint replaced (0 while still running). */
  count: number;
  summary: string;
  live?: boolean;
  /** A failed manual `/compact` shows its message instead of a fold. */
  error?: string;
}

/** A run of process rows: it ends as soon as the assistant starts replying. */
export interface ProcessBlock {
  kind: "process";
  id: string;
  steps: Step[];
}

/** One assistant reply paragraph that stands between process groups. */
export interface TextBlock {
  kind: "text";
  id: string;
  text: string;
}

/** Interleaved process and reply blocks of one assistant turn. */
export type TurnBlock = ProcessBlock | TextBlock;

export interface ProcessCountBuckets {
  commands?: number;
  edits?: number;
  thoughts?: number;
  reads?: number;
  tools?: number;
}

export interface AssistantEntry {
  kind: "assistant";
  id: string;
  blocks: TurnBlock[];
  cards: ScheduleRecord[];
  /** Persisted `exit_plan_mode` markdown files, newest revision only. */
  planCards: PlanCard[];
  /** Dispatched worker tasks, newest last. */
  taskCards: TaskCard[];
  /** Completed worker reports, each rendered as its own completion card. */
  taskReports: TaskReportCard[];
  /** Files declared by `present`, in declaration order with later paths winning. */
  presented: PresentedFile[];
  /** Changed-files summaries attached to this assistant row (one per turn). */
  workspaceChanges?: WorkspaceChangesSummary[];
  /** Worker summary for this round, rendered after files and before actions. */
  workerSummary?: WorkerSummary;
  /** App-to-lead messages delivered with this turn (deduped by record id). */
  appMessages?: AppMessageRecord[];
  /** Web sources gathered this turn, numbered from 1 and deduped by URL. */
  citations: Citation[];
  live: boolean;
  startedAt: number;
  durationMs?: number;
  stopReason?: string;
  error?: string;
  finalized: boolean;
  turnCount?: number;
  metrics?: AssistantMetrics;
  /** Outline buckets shown on the collapsed process row before tools load. */
  processCounts?: ProcessCountBuckets;
  /** Tool bodies for these seqs have not been fetched yet. */
  processPending?: boolean;
  /** Child-session seqs that fill this row when process bodies load. */
  processSeqs?: number[];
}

export type Entry = UserEntry | ReminderEntry | CompactEntry | AssistantEntry;
