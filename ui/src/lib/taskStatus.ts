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
