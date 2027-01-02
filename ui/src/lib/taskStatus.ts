/** Locale key for one task status wire value. */
export function taskStatusKey(status: string): string {
  if (status === "draft") return "task.status.draft";
  if (status === "pending") return "task.status.pending";
  if (status === "completed") return "task.status.completed";
  if (status === "failed") return "task.status.failed";
  if (status === "waiting_user") return "task.status.waitingUser";
  if (status === "interrupted") return "task.status.interrupted";
  if (status === "sleeping") return "task.status.sleeping";
  if (status === "retrying") return "task.status.retrying";
  return "task.status.working";
}

/**
 * Statuses that still occupy the live task list. `working` is the live
 * wire value workers emit; `running` is the SQLite status at dispatch.
 */
export function isRunningTaskStatus(status: string): boolean {
  return (
    status === "running" ||
    status === "working" ||
    status === "retrying" ||
    status === "waiting_user"
  );
}

/**
 * Whether a task still has a live slot or a queued run. Only these statuses
 * offer the card's interrupt action; a settled card must never show it.
 */
export function isLiveTaskStatus(status: string): boolean {
  return status === "pending" || isRunningTaskStatus(status);
}

/**
 * Terminal statuses are sticky on a dispatch card: a late live event from the
 * worker (for example `working` or `waiting_user`) must not revive them.
 */
export function isTerminalTaskStatus(status: string | undefined): boolean {
  return status === "interrupted" || status === "completed" || status === "failed";
}

/**
 * A blank task created from the sidebar. No worker exists until its first
 * message, so it is neither live nor terminal.
 */
export function isDraftTaskStatus(status: string | null | undefined): boolean {
  return status === "draft";
}

/** Worker events that prove a draft's first run has begun. */
const DRAFT_START_EVENTS = new Set([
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
]);

/**
 * Status a draft moves to after one `subagent` event, or `undefined` to stay
 * a draft. `mode` and `context` events report the sub-agent's own status
 * (often `sleeping` or `working`) even though no run has started.
 */
export function draftStatusAfterEvent(
  kind: string,
  status?: string,
): string | undefined {
  if (
    kind === "mode" ||
    kind === "context" ||
    kind === "workspace-changes" ||
    kind === "error"
  ) {
    return undefined;
  }
  if (kind === "waiting-user") return "waiting_user";
  if (kind === "retry") return "retrying";
  if (kind === "interrupted") return "interrupted";
  const reported = status && !isDraftTaskStatus(status) ? status : undefined;
  if (DRAFT_START_EVENTS.has(kind)) {
    // A `message` event may still carry the worker's idle status.
    return reported && isLiveTaskStatus(reported) ? reported : "working";
  }
  if (kind === "turn-end") return reported;
  // The spawn descriptor has no event kind; unknown kinds need a live status.
  return reported && isLiveTaskStatus(reported) ? reported : undefined;
}

/** Map a dispatch status onto the compact list glyph. */
export function taskListMarkStatus(
  status: string,
): "pending" | "in_progress" | "completed" | "cancelled" {
  if (status === "completed") return "completed";
  if (status === "failed" || status === "interrupted") return "cancelled";
  if (isRunningTaskStatus(status)) return "in_progress";
  return "pending";
}
