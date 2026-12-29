import type { Entry, TaskCard } from "../types";

const TASK_SIDEBAR_KEY = "xgrass.taskSidebar";
const TASK_SIDEBAR_WIDTH_KEY = "xgrass.taskSidebarWidth";

export const MIN_TASK_SIDEBAR_WIDTH = 180;
export const MAX_TASK_SIDEBAR_WIDTH = 480;
export const DEFAULT_TASK_SIDEBAR_WIDTH = 240;
const TASK_SIDEBAR_WIDTH_STEP = 16;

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

export function clampTaskSidebarWidth(
  value: number,
  max = MAX_TASK_SIDEBAR_WIDTH,
): number {
  const hi = Math.max(
    MIN_TASK_SIDEBAR_WIDTH,
    Math.min(MAX_TASK_SIDEBAR_WIDTH, max),
  );
  if (!Number.isFinite(value)) return DEFAULT_TASK_SIDEBAR_WIDTH;
  return Math.min(hi, Math.max(MIN_TASK_SIDEBAR_WIDTH, Math.round(value)));
}

export function normalizeTaskSidebarWidth(value: unknown): number {
  if (typeof value === "number") return clampTaskSidebarWidth(value);
  if (typeof value === "string" && value.trim() !== "") {
    const parsed = Number(value);
    if (Number.isFinite(parsed)) return clampTaskSidebarWidth(parsed);
  }
  return DEFAULT_TASK_SIDEBAR_WIDTH;
}

/** Pointer x is the sidebar's right edge. */
export function taskSidebarWidthFromPointer(
  clientX: number,
  left: number,
  max = MAX_TASK_SIDEBAR_WIDTH,
): number {
  return clampTaskSidebarWidth(clientX - left, max);
}

/** Keyboard: ArrowRight grows the rail; Home/End jump to the clamps. */
export function taskSidebarWidthForKey(
  current: number,
  key: string,
): number | null {
  switch (key) {
    case "ArrowRight":
      return clampTaskSidebarWidth(current + TASK_SIDEBAR_WIDTH_STEP);
    case "ArrowLeft":
      return clampTaskSidebarWidth(current - TASK_SIDEBAR_WIDTH_STEP);
    case "Home":
      return MIN_TASK_SIDEBAR_WIDTH;
    case "End":
      return MAX_TASK_SIDEBAR_WIDTH;
    default:
      return null;
  }
}

export function detectTaskSidebarWidth(): number {
  try {
    return normalizeTaskSidebarWidth(localStorage.getItem(TASK_SIDEBAR_WIDTH_KEY));
  } catch {
    return DEFAULT_TASK_SIDEBAR_WIDTH;
  }
}

export function saveTaskSidebarWidth(width: number): void {
  try {
    localStorage.setItem(
      TASK_SIDEBAR_WIDTH_KEY,
      String(clampTaskSidebarWidth(width)),
    );
  } catch {
    // Storage can be unavailable in private modes.
  }
}
