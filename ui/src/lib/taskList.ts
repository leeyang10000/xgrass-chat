import type { Entry, TaskCard } from "../types";

const TASK_SIDEBAR_KEY = "xgrass.taskSidebar";

/** Latest dispatch card per task id, newest first. */
export function latestTaskCards(entries: Entry[]): TaskCard[] {
  const byId = new Map<number, TaskCard>();
  for (const entry of entries) {
    if (entry.kind !== "assistant") continue;
    for (const card of entry.taskCards) {
      const previous = byId.get(card.taskId);
      byId.set(card.taskId, {
        ...previous,
        ...card,
        createdAt: card.createdAt ?? previous?.createdAt ?? entry.startedAt,
      });
    }
  }
  return Array.from(byId.values()).sort((left, right) => right.taskId - left.taskId);
}

/** Filter sidebar rows by id, title, worker, status, or instruction text. */
export function filterTaskCards(
  tasks: readonly TaskCard[],
  query: string,
  statusLabel: (status: string) => string = () => "",
): TaskCard[] {
  const needle = query.trim().toLowerCase();
  if (!needle) return [...tasks];
  return tasks.filter((task) => {
    const parts = [
      `#${task.taskId}`,
      String(task.taskId),
      task.title ?? "",
      task.task,
      task.subAgentName,
      task.className,
      task.status,
      statusLabel(task.status),
    ];
    return parts.some((part) => part.toLowerCase().includes(needle));
  });
}

/** Sidebar visibility on this device; open until the user hides it. */
export function detectTaskSidebarOpen(): boolean {
  try {
    return localStorage.getItem(TASK_SIDEBAR_KEY) !== "0";
  } catch {
    return true;
  }
}

export function saveTaskSidebarOpen(open: boolean): void {
  try {
    localStorage.setItem(TASK_SIDEBAR_KEY, open ? "1" : "0");
  } catch {
    // Storage can be unavailable in private modes.
  }
}
