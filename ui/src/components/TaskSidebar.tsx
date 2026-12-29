import { useMemo, useRef, useState, type KeyboardEvent, type PointerEvent, type ReactNode } from "react";
import { ListChecks, Search } from "lucide-react";
import type { TaskCard } from "../types";
import { formatDateTime, formatExactDateTime } from "../format";
import {
  MAX_TASK_SIDEBAR_WIDTH,
  MIN_TASK_SIDEBAR_WIDTH,
  detectTaskSidebarWidth,
  filterTaskCards,
  saveTaskSidebarWidth,
  taskSidebarWidthForKey,
  taskSidebarWidthFromPointer,
} from "../lib/taskList";
import { useLocale } from "../lib/locale";
import { isRunningTaskStatus, taskListMarkStatus, taskStatusKey } from "../lib/taskStatus";
import { taskRowTitle } from "../lib/taskTitle";
import { TodoMark } from "./TodoListPanel";

/** Leave this much of the chat column when dragging the rail. */
const CHAT_PANE_MIN = 280;

/**
 * Main-agent left rail: every dispatched sub-agent task in this conversation.
 * Clicking a row opens the same TaskPreview the transcript card opens.
 */
export function TaskSidebar({
  tasks,
  selectedId,
  onOpen,
  chrome,
}: {
  tasks: TaskCard[];
  selectedId?: number | null;
  onOpen: (taskId: number) => void;
  chrome?: ReactNode;
}) {
  const { t, locale } = useLocale();
  const [query, setQuery] = useState("");
  const [width, setWidth] = useState(detectTaskSidebarWidth);
  const [dragging, setDragging] = useState(false);
  const sidebarRef = useRef<HTMLElement>(null);
  const dragRef = useRef<{ left: number; max: number } | null>(null);
  const latestWidthRef = useRef(width);
  const running = tasks.filter((task) => isRunningTaskStatus(task.status)).length;
  const visible = useMemo(
    () => filterTaskCards(tasks, query, (status) => t(taskStatusKey(status))),
    [tasks, query, t],
  );

  const commitWidth = (next: number) => {
    latestWidthRef.current = next;
    setWidth(next);
    saveTaskSidebarWidth(next);
  };

  const beginDrag = (event: PointerEvent<HTMLDivElement>) => {
    if (event.button !== 0) return;
    const sidebar = sidebarRef.current;
    const body = sidebar?.parentElement;
    if (!sidebar || !body) return;
    const rect = sidebar.getBoundingClientRect();
    const bodyWidth = body.getBoundingClientRect().width;
    if (rect.width <= 0) return;
    event.preventDefault();
    event.currentTarget.setPointerCapture(event.pointerId);
    dragRef.current = {
      left: rect.left,
      max: Math.max(MIN_TASK_SIDEBAR_WIDTH, bodyWidth - CHAT_PANE_MIN),
    };
    setDragging(true);
  };

  const moveDrag = (event: PointerEvent<HTMLDivElement>) => {
    const drag = dragRef.current;
    if (!drag) return;
    const next = taskSidebarWidthFromPointer(event.clientX, drag.left, drag.max);
    latestWidthRef.current = next;
    setWidth(next);
  };

  const endDrag = (event: PointerEvent<HTMLDivElement>) => {
    if (!dragRef.current) return;
    dragRef.current = null;
    if (event.currentTarget.hasPointerCapture(event.pointerId)) {
      event.currentTarget.releasePointerCapture(event.pointerId);
    }
    setDragging(false);
    saveTaskSidebarWidth(latestWidthRef.current);
  };

  const onKeyDown = (event: KeyboardEvent<HTMLDivElement>) => {
    const next = taskSidebarWidthForKey(width, event.key);
    if (next === null) return;
    event.preventDefault();
    commitWidth(next);
  };

  return (
    <aside
      ref={sidebarRef}
      className="task-sidebar"
      id="task-sidebar"
      aria-label={t("tasklist.title")}
      data-dragging={dragging || undefined}
      style={{ width }}
    >
      <header className="task-sidebar-head">
        <ListChecks size={14} strokeWidth={1.75} aria-hidden="true" />
        <span className="task-sidebar-title">{t("tasklist.title")}</span>
        {running > 0 ? (
          <span className="task-sidebar-count">
            {t("tasklist.running", { count: running })}
          </span>
        ) : tasks.length > 0 ? (
          <span className="task-sidebar-count">
            {t("tasklist.count", { count: tasks.length })}
          </span>
        ) : null}
      </header>
      {tasks.length > 0 ? (
        <label className="task-sidebar-search">
          <Search size={14} strokeWidth={1.8} aria-hidden="true" />
          <input
            type="text"
            autoComplete="off"
            spellCheck={false}
            value={query}
            onChange={(event) => setQuery(event.target.value)}
            placeholder={t("tasklist.searchPlaceholder")}
            aria-label={t("tasklist.search")}
          />
        </label>
      ) : null}
      {tasks.length === 0 ? (
        <div className="task-sidebar-empty">
          <ListChecks size={22} strokeWidth={1.5} aria-hidden="true" />
          <div className="task-sidebar-empty-title">{t("tasklist.empty")}</div>
          <p className="task-sidebar-empty-hint">{t("tasklist.emptyHint")}</p>
        </div>
      ) : visible.length === 0 ? (
        <div className="task-sidebar-empty">
          <Search size={22} strokeWidth={1.5} aria-hidden="true" />
          <div className="task-sidebar-empty-title">{t("tasklist.noMatches")}</div>
        </div>
      ) : (
        <ul className="task-sidebar-rows">
          {visible.map((task) => {
            const label = taskRowTitle(task.taskId, task.task, task.title);
            const selected = task.taskId === selectedId;
            const stamp = task.createdAt
              ? formatDateTime(task.createdAt)
              : undefined;
            return (
              <li key={task.taskId}>
                <button
                  type="button"
                  className="task-list-item task-list-item-button task-sidebar-item"
                  data-selected={selected || undefined}
                  data-status={task.status}
                  title={task.task}
                  aria-current={selected ? "true" : undefined}
                  onClick={() => onOpen(task.taskId)}
                >
                  <TodoMark status={taskListMarkStatus(task.status)} />
                  <span className="task-sidebar-copy">
                    <span className="task-list-text">{label}</span>
                    <span
                      className="task-sidebar-meta"
                      title={
                        task.createdAt
                          ? formatExactDateTime(task.createdAt, locale)
                          : undefined
                      }
                    >
                      {task.subAgentName}
                      <span aria-hidden="true"> · </span>
                      {t(taskStatusKey(task.status))}
                      {stamp ? (
                        <>
                          <span aria-hidden="true"> · </span>
                          {stamp}
                        </>
                      ) : null}
                    </span>
                  </span>
                </button>
              </li>
            );
          })}
        </ul>
      )}
      {chrome ? (
        <div className="task-sidebar-chrome">{chrome}</div>
      ) : null}
      <div
        className="task-sidebar-resizer"
        role="separator"
        aria-orientation="vertical"
        aria-label={t("tasklist.resizer")}
        aria-valuemin={MIN_TASK_SIDEBAR_WIDTH}
        aria-valuemax={MAX_TASK_SIDEBAR_WIDTH}
        aria-valuenow={width}
        tabIndex={0}
        onPointerDown={beginDrag}
        onPointerMove={moveDrag}
        onPointerUp={endDrag}
        onPointerCancel={endDrag}
        onKeyDown={onKeyDown}
      />
    </aside>
  );
}
