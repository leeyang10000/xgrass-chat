import type { TaskPreviewPayload } from "../types";

/** Fields the chat cards already have before `/preview` returns. */
export type TaskPreviewHint = {
  task?: string;
  title?: string;
  status?: string;
  subAgentId?: number;
  subAgentName?: string;
  classId?: number;
  className?: string;
  sessionId?: string | null;
};

export type TaskPreviewView = "meta" | "full" | "outline";

export type PreviewLoadState = {
  payload: TaskPreviewPayload | null;
  full: boolean;
};

/** Paint task/class fields immediately from a dispatch or report card. */
export function hintToPayload(
  taskId: number,
  hint?: TaskPreviewHint | null,
): TaskPreviewPayload | null {
  if (!hint) return null;
  const classId = hint.classId ?? 0;
  const subAgentId = hint.subAgentId ?? 0;
  return {
    task: {
      id: taskId,
      classId,
      subAgentId,
      task: hint.task ?? "",
      status: hint.status ?? "",
      sessionId: hint.sessionId,
      createdAt: "",
      updatedAt: "",
    },
    subAgent: {
      id: subAgentId,
      classId,
      name: hint.subAgentName ?? "",
      status: "",
      createdAt: "",
      updatedAt: "",
    },
    class: {
      id: classId,
      name: hint.className ?? "",
      description: "",
      systemPrompt: "",
      mcp: [],
      tools: [],
      skills: [],
      createdAt: "",
      updatedAt: "",
    },
    messages: [],
    summary: null,
  };
}

/** A late metadata response must not replace a complete transcript payload. */
export function applyPreviewResponse(
  state: PreviewLoadState,
  incoming: TaskPreviewPayload,
  incomingFull: boolean,
): PreviewLoadState {
  if (!incomingFull && state.full) return state;
  return {
    payload: incoming,
    full: state.full || incomingFull,
  };
}

/**
 * Overlay events that would keep or reopen a live worker turn. After the user
 * hits stop, leftover SSE from the dropped run must not restore「正在思考」.
 */
const WORKER_LIVE_EVENT_KINDS = new Set([
  "message",
  "turn-start",
  "step-start",
  "text-delta",
  "reasoning-delta",
  "tool-start",
  "tool-end",
  "retry",
  "waiting-user",
  "question-answered",
  "question-unanswered",
  "mode",
  "error",
  "turn-end",
]);

/** True when a user stop should ignore this worker overlay event. */
export function shouldDropWorkerLiveEvent(
  stopRequested: boolean,
  kind: string,
): boolean {
  return stopRequested && WORKER_LIVE_EVENT_KINDS.has(kind);
}

/** Deduplicate in-flight preview GETs (React StrictMode remounts, rapid reopen). */
export function createPreviewLoader(
  request: (taskId: number, view: TaskPreviewView) => Promise<TaskPreviewPayload>,
): (taskId: number, view?: TaskPreviewView) => Promise<TaskPreviewPayload> {
  const inflight = new Map<string, Promise<TaskPreviewPayload>>();
  return (taskId, view = "outline") => {
    const key = `${view}:${taskId}`;
    const existing = inflight.get(key);
    if (existing) return existing;
    const promise = request(taskId, view).finally(() => {
      if (inflight.get(key) === promise) inflight.delete(key);
    });
    inflight.set(key, promise);
    return promise;
  };
}
