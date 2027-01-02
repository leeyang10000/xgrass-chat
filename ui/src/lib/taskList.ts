import { taskCardFromRecord } from "../history.ts";
import type { Entry, NewTaskPayload, TaskCard, TaskListPayload } from "../types.ts";
import { draftStatusAfterEvent, isDraftTaskStatus } from "./taskStatus.ts";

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

/** Overlay wins on id collision so live events beat a just-fetched page. */
export function mergeTaskCards(
  base: TaskCard[],
  overlay: TaskCard[],
): TaskCard[] {
  const byId = new Map<number, TaskCard>();
  for (const card of base) byId.set(card.taskId, card);
  for (const card of overlay) {
    const previous = byId.get(card.taskId);
    // A task never returns to draft, so a draft overlay is the stale copy.
    if (previous && isDraftTaskStatus(card.status) && !isDraftTaskStatus(previous.status)) {
      continue;
    }
    byId.set(
      card.taskId,
      previous
        ? {
            ...previous,
            ...card,
            createdAt: card.createdAt ?? previous.createdAt,
          }
        : card,
    );
  }
  return Array.from(byId.values()).sort((left, right) => right.taskId - left.taskId);
}

/** Patch a loaded row; unknown ids stay unloaded until their page arrives. */
export function patchTaskCard(
  tasks: TaskCard[],
  taskId: number,
  patch: Partial<TaskCard>,
): TaskCard[] {
  let changed = false;
  const next = tasks.map((task) => {
    if (task.taskId !== taskId) return task;
    changed = true;
    return { ...task, ...patch };
  });
  return changed ? next : tasks;
}

/** Sidebar rows need only an id; a draft may arrive before it has a worker. */
function taskListCardFromRecord(raw: unknown): TaskCard | undefined {
  const card = taskCardFromRecord(raw);
  if (card || !raw || typeof raw !== "object") return card;
  const record = raw as Record<string, unknown>;
  if (typeof record.taskId !== "number" || !Number.isFinite(record.taskId)) {
    return undefined;
  }
  return taskCardFromRecord({
    ...record,
    subAgentId: typeof record.subAgentId === "number" ? record.subAgentId : 0,
    subAgentName: typeof record.subAgentName === "string" ? record.subAgentName : "",
  });
}

/** Parse `POST /api/tasks/new`; throws when the host did not create a task. */
export function parseNewTaskPayload(raw: unknown, fallbackTitle = ""): NewTaskPayload {
  if (!raw || typeof raw !== "object" || Array.isArray(raw)) {
    throw new Error("Invalid new task response");
  }
  const record = raw as Record<string, unknown>;
  if (record.ok === false) {
    throw new Error(
      typeof record.error === "string" && record.error ? record.error : "New task failed",
    );
  }
  const item =
    record.task && typeof record.task === "object" && !Array.isArray(record.task)
      ? (record.task as Record<string, unknown>)
      : null;
  const id = typeof record.taskId === "number" ? record.taskId : item?.taskId;
  if (
    typeof id !== "number" ||
    !Number.isInteger(id) ||
    id <= 0 ||
    (!item && record.ok !== true)
  ) {
    throw new Error("Invalid new task response");
  }
  const task = taskListCardFromRecord({
    ...item,
    taskId: id,
    status: typeof item?.status === "string" && item.status ? item.status : "draft",
  })!;
  if (isDraftTaskStatus(task.status) && !task.title?.trim() && fallbackTitle) {
    task.title = fallbackTitle;
  }
  return { taskId: id, reused: record.reused === true, task };
}

/** Apply one live `subagent` event to a loaded row. */
export function applyTaskListEvent(
  tasks: TaskCard[],
  taskId: number,
  kind: string,
  patch: Partial<TaskCard>,
): TaskCard[] {
  const current = tasks.find((task) => task.taskId === taskId);
  if (!current || !isDraftTaskStatus(current.status)) {
    if (isDraftTaskStatus(patch.status)) {
      const { status: _stale, ...rest } = patch;
      return patchTaskCard(tasks, taskId, rest);
    }
    return patchTaskCard(tasks, taskId, patch);
  }
  const status = draftStatusAfterEvent(kind, patch.status);
  return status ? patchTaskCard(tasks, taskId, { ...patch, status }) : tasks;
}

/**
 * Adopt the server's title, text and worker for a started draft. Live events
 * stay authoritative for status unless the row still reads as a draft.
 */
export function refreshStartedTaskCard(tasks: TaskCard[], fresh: TaskCard): TaskCard[] {
  if (isDraftTaskStatus(fresh.status)) return tasks;
  const current = tasks.find((task) => task.taskId === fresh.taskId);
  if (!current) return mergeTaskCards(tasks, [fresh]);
  const { status, ...fields } = fresh;
  return patchTaskCard(tasks, fresh.taskId, {
    ...fields,
    title: fresh.title ?? "",
    sessionId: fresh.sessionId ?? current.sessionId ?? null,
    createdAt: fresh.createdAt ?? current.createdAt,
    status: isDraftTaskStatus(current.status) ? status : current.status,
  });
}

export function parseTaskListPayload(raw: unknown): TaskListPayload {
  if (!raw || typeof raw !== "object") {
    return { tasks: [], hasMore: false, beforeId: null, total: 0 };
  }
  const record = raw as Record<string, unknown>;
  const tasks = Array.isArray(record.tasks)
    ? record.tasks
        .map(taskListCardFromRecord)
        .filter((card): card is TaskCard => Boolean(card))
    : [];
  const beforeId =
    typeof record.beforeId === "number" && Number.isFinite(record.beforeId)
      ? record.beforeId
      : null;
  const total =
    typeof record.total === "number" && Number.isFinite(record.total)
      ? Math.max(0, Math.floor(record.total))
      : tasks.length;
  return {
    tasks,
    hasMore: record.hasMore === true,
    beforeId,
    total,
  };
}

/** True when the sidebar list is within `slack` px of its bottom. */
export function nearTaskListBottom(
  node: { scrollTop: number; clientHeight: number; scrollHeight: number },
  slack = 80,
): boolean {
  return node.scrollTop + node.clientHeight >= node.scrollHeight - slack;
}

/** True when the loaded rows do not fill the sidebar viewport. */
export function taskListNeedsFill(node: {
  clientHeight: number;
  scrollHeight: number;
}): boolean {
  return node.scrollHeight <= node.clientHeight + 8;
}

/** True when the scroller should fetch the next page without a button. */
export function taskListShouldPage(node: {
  scrollTop: number;
  clientHeight: number;
  scrollHeight: number;
}): boolean {
  return taskListNeedsFill(node) || nearTaskListBottom(node);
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

/** Sidebar visibility on this device; closed until the user opens it. */
export function detectTaskSidebarOpen(): boolean {
  try {
    return localStorage.getItem(TASK_SIDEBAR_KEY) === "1";
  } catch {
    return false;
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

/** Max rail width that still leaves `paneMin` px for the chat column. */
export function taskSidebarDragMax(
  containerWidth: number,
  paneMin: number,
  cap = MAX_TASK_SIDEBAR_WIDTH,
): number {
  if (!Number.isFinite(containerWidth) || containerWidth <= 0) {
    return MIN_TASK_SIDEBAR_WIDTH;
  }
  return clampTaskSidebarWidth(containerWidth - paneMin, cap);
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
