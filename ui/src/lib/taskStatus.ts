/** Locale key for one task status wire value. */
export function taskStatusKey(status: string): string {
  if (status === "pending") return "task.status.pending";
  if (status === "completed") return "task.status.completed";
  if (status === "failed") return "task.status.failed";
  if (status === "waiting_user") return "task.status.waitingUser";
  if (status === "interrupted") return "task.status.interrupted";
  if (status === "sleeping") return "task.status.sleeping";
  return "task.status.working";
}

/**
 * Whether a task still has a live slot or a queued run. Only these statuses
 * offer the card's interrupt action; a settled card must never show it.
 */
export function isLiveTaskStatus(status: string): boolean {
  return (
    status === "pending" || status === "running" || status === "waiting_user"
  );
}
