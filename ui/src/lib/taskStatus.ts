/** Locale key for one task status wire value. */
export function taskStatusKey(status: string): string {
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

/** Map a dispatch status onto the compact list glyph. */
export function taskListMarkStatus(
  status: string,
): "pending" | "in_progress" | "completed" | "cancelled" {
  if (status === "completed") return "completed";
  if (status === "failed" || status === "interrupted") return "cancelled";
  if (isRunningTaskStatus(status)) return "in_progress";
  return "pending";
}
