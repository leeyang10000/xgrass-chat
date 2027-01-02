import type { Entry, PresentedFile, TaskCard, TaskPreviewPayload } from "../types";
import { mergePresentedFiles, presentedFilesFrom, presentedFromTool } from "../present.ts";
import { draftStatusAfterEvent, isDraftTaskStatus } from "./taskStatus.ts";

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

export function taskCardHint(card: TaskCard): TaskPreviewHint {
  return {
    task: card.task,
    title: card.title,
    status: card.status,
    subAgentId: card.subAgentId,
    subAgentName: card.subAgentName,
    classId: card.classId,
    className: card.className,
    sessionId: card.sessionId,
  };
}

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

/** Fill the parts a draft without a worker or session may leave null. */
export function normalizeTaskPreview(data: TaskPreviewPayload): TaskPreviewPayload {
  const complete =
    data.subAgent &&
    data.class &&
    Array.isArray(data.class.skills) &&
    Array.isArray(data.messages) &&
    typeof data.task.task === "string" &&
    typeof data.task.subAgentId === "number" &&
    typeof data.task.classId === "number";
  if (complete) return data;
  const subAgentId = data.task.subAgentId ?? data.subAgent?.id ?? 0;
  const classId = data.task.classId ?? data.class?.id ?? 0;
  const blank = hintToPayload(data.task.id, { subAgentId, classId })!;
  return {
    ...data,
    task: { ...data.task, subAgentId, classId, task: data.task.task ?? "" },
    subAgent: data.subAgent ?? blank.subAgent,
    class: data.class
      ? { ...data.class, skills: Array.isArray(data.class.skills) ? data.class.skills : [] }
      : blank.class,
    messages: Array.isArray(data.messages) ? data.messages : [],
  };
}

/** The host's catalog count, or `undefined` when the host does not send one. */
export function catalogDeliveryCount(data: TaskPreviewPayload | null): number | undefined {
  const count = data?.deliveryCount;
  return typeof count === "number" && Number.isFinite(count) && count >= 0
    ? count
    : undefined;
}

/**
 * Delivered files of one task. The host catalog wins; older hosts fall back
 * to the files declared in the transcript. Raw messages are read too because
 * merging rounds into one entry keeps only the newest summary.
 */
export function taskDeliveryCount(
  data: TaskPreviewPayload | null,
  entries: Entry[],
): number {
  const catalog = catalogDeliveryCount(data);
  if (catalog !== undefined) return catalog;
  const files: PresentedFile[] = presentedFilesFrom(data?.summary?.files);
  for (const item of data?.messages ?? []) {
    if (item.role !== "assistant") continue;
    files.push(...presentedFilesFrom(item.presented));
    files.push(...presentedFilesFrom(item.workerSummary?.files));
    for (const tool of item.tools ?? []) files.push(...presentedFromTool(tool));
  }
  for (const entry of entries) {
    if (entry.kind !== "assistant") continue;
    files.push(...entry.presented, ...(entry.workerSummary?.files ?? []));
  }
  return mergePresentedFiles([], files).length;
}

/** The task pane reads `running`; live worker events say `working`. */
function paneStatus(status: string): string {
  return status === "working" ? "running" : status;
}

/** Pane status after a live event reaches a draft, else `undefined`. */
export function draftPaneStatusAfterEvent(
  kind: string,
  status?: string,
): string | undefined {
  const next = draftStatusAfterEvent(kind, status);
  if (!next) return undefined;
  return next === "pending" ? "running" : paneStatus(next);
}

/**
 * Fold refreshed metadata of a started draft into the open pane. The
 * transcript and any status already learned from live events are kept.
 */
export function mergeStartedDraftPreview(
  current: TaskPreviewPayload,
  fresh: TaskPreviewPayload,
): TaskPreviewPayload {
  if (isDraftTaskStatus(fresh.task.status)) return current;
  const keepStatus = !isDraftTaskStatus(current.task.status);
  return {
    ...current,
    task: {
      ...current.task,
      ...fresh.task,
      sessionId: fresh.task.sessionId ?? current.task.sessionId ?? null,
      status: keepStatus ? current.task.status : paneStatus(fresh.task.status),
    },
    subAgent: fresh.subAgent,
    class: fresh.class,
  };
}

type TitleSource = { task?: string; title?: string; status?: string };

/**
 * Header fields for a task that was opened as a draft. After the first
 * message the placeholder title gives way to the host's derived title, or to
 * the message itself until that arrives.
 */
export function draftPaneTitle(
  status: string,
  sources: {
    hint?: TitleSource | null;
    card?: TitleSource | null;
    task?: TitleSource | null;
    sent?: string;
  },
): { task: string; title?: string } {
  const { hint, card, task, sent = "" } = sources;
  if (isDraftTaskStatus(status)) {
    return { task: "", title: card?.title || task?.title || hint?.title };
  }
  const placeholder = (hint?.title ?? "").trim();
  const started = [card, task].filter(
    (source): source is TitleSource =>
      Boolean(source?.status) && !isDraftTaskStatus(source?.status),
  );
  const filled =
    started.find((source) => source.task?.trim()) ??
    started.find((source) => source.title?.trim() && source.title.trim() !== placeholder);
  if (filled) return { task: filled.task ?? "", title: filled.title };
  if (sent.trim()) return { task: sent };
  return { task: "", title: started[0]?.title || hint?.title || task?.title };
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
