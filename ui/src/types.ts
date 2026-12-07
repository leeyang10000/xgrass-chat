export interface Meta {
  provider: string;
  model: string;
  workdir: string;
  thinking: string;
  schedules: number;
  skills?: Array<{ name: string; description: string }>;
  mcp?: {
    configPath?: string | null;
    servers?: Array<{ name: string; transport: string; enabled: boolean }>;
  };
}

export interface SettingsView {
  provider: string;
  model: string;
  baseUrl: string;
  workdir: string;
  thinking: string;
  theme?: string | null;
  palette?: string | null;
  hasApiKey: boolean;
}

export interface SettingsInput {
  workdir?: string;
  thinking?: string;
}

export type ProviderSource = "builtin" | "catalog" | "custom";

export interface ProviderModel {
  id: string;
  name: string;
}

/** A stored provider as the UI sees it: the API key is only a boolean. */
export interface ProviderView {
  id: string;
  displayName: string;
  baseUrl: string;
  models: ProviderModel[];
  builtin: boolean;
  source: ProviderSource;
  hasApiKey: boolean;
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

export interface ProvidersPayload {
  providers: ProviderView[];
  activeProvider?: string | null;
  activeModel?: string | null;
}

export interface AppearanceInput {
  theme?: string;
  palette?: string;
}

/** A picked file travelling to the backend (bytes as base64). */
export interface AttachmentInput {
  name: string;
  data: string;
}

/** Files referenced by a user message in the transcript. */
export interface AttachmentRef {
  name: string;
  path: string;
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
}

export interface ReminderRef {
  scheduleId?: string | null;
  occurrenceAt?: string | null;
  prompt?: string | null;
}

export interface HistoryTool {
  id: string;
  name: string;
  args: Record<string, unknown>;
  content?: string;
  isError?: boolean;
  details?: { schedule?: ScheduleRecord; schedules?: ScheduleRecord[] } | null;
}

export type HistoryItem =
  | {
      role: "user";
      text: string;
      timestamp: number;
      attachments?: AttachmentRef[];
      reminder?: ReminderRef | null;
    }
  | {
      role: "assistant";
      text: string;
      thinking: string;
      timestamp: number;
      tools: HistoryTool[];
      stopReason: string;
      error?: string | null;
    };

export interface HistoryPayload {
  messages: HistoryItem[];
  schedules: ScheduleRecord[];
}

export type ChatEvent =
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
  | { type: "context"; input_tokens?: number; output_tokens?: number }
  | { type: "turn-start"; turn: number }
  | { type: "turn-end"; turn: number; duration_ms: number }
  | { type: "schedule-created"; schedule: ScheduleRecord }
  | { type: "schedule-trigger"; schedule: ScheduleRecord; occurrence_at: number }
  | { type: "done"; duration_ms?: number }
  | { type: "error"; message: string };

export interface ToolStep {
  kind: "tool";
  id: string;
  name: string;
  args: Record<string, unknown>;
  content: string;
  isError: boolean;
  running: boolean;
  details?: Record<string, unknown> | null;
}

export interface ThinkingStep {
  kind: "thinking";
  id: string;
  text: string;
  running: boolean;
}

export type Step = ToolStep | ThinkingStep;

export interface UserEntry {
  kind: "user";
  id: string;
  text: string;
  timestamp: number;
  attachments?: AttachmentRef[];
  queued?: boolean;
}

export interface ReminderEntry {
  kind: "reminder";
  id: string;
  schedule: ScheduleRecord;
  occurrenceAt: number | string;
  prompt?: string;
}

export interface AssistantEntry {
  kind: "assistant";
  id: string;
  steps: Step[];
  cards: ScheduleRecord[];
  text: string;
  live: boolean;
  startedAt: number;
  durationMs?: number;
  stopReason?: string;
  error?: string;
  finalized: boolean;
  turnCount?: number;
}

export type Entry = UserEntry | ReminderEntry | AssistantEntry;

export interface ToastState {
  id: number;
  message: string;
}
