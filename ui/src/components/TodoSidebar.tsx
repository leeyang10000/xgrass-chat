import {
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  type KeyboardEvent,
  type PointerEvent,
} from "react";
import { ListChecks, Search } from "lucide-react";
import type { TodoItem, TodoStatus } from "../types";
import {
  DEFAULT_TASK_SIDEBAR_WIDTH,
  MIN_TASK_SIDEBAR_WIDTH,
  clampTaskSidebarWidth,
  taskSidebarWidthForKey,
  taskSidebarWidthFromPointer,
} from "../lib/taskList";
import { useLocale } from "../lib/locale";
import { TodoMark } from "./TodoListPanel";

const TODO_SIDEBAR_OPEN_KEY = "xgrass.todoSidebarOpen";
const TODO_SIDEBAR_WIDTH_KEY = "xgrass.todoSidebarWidth";
const MAX_TODO_SIDEBAR_WIDTH = 320;
const CHAT_PANE_MIN = 280;
const STATUS_LABEL: Record<TodoStatus, "todolist.status.pending" | "todolist.status.inProgress" | "todolist.status.completed" | "todolist.status.cancelled"> =
  {
    pending: "todolist.status.pending",
    in_progress: "todolist.status.inProgress",
    completed: "todolist.status.completed",
    cancelled: "todolist.status.cancelled",
  };

/** Overlay to-do rail visibility; open until the user hides it. */
export function detectTodoSidebarOpen(): boolean {
  try {
    return localStorage.getItem(TODO_SIDEBAR_OPEN_KEY) !== "0";
  } catch {
    return true;
  }
}

export function saveTodoSidebarOpen(open: boolean): void {
  try {
    localStorage.setItem(TODO_SIDEBAR_OPEN_KEY, open ? "1" : "0");
  } catch {
    // Storage can be unavailable in private modes.
  }
}

function detectWidth(): number {
  try {
    const stored = localStorage.getItem(TODO_SIDEBAR_WIDTH_KEY);
    if (stored == null) return DEFAULT_TASK_SIDEBAR_WIDTH;
    return clampTaskSidebarWidth(Number(stored), MAX_TODO_SIDEBAR_WIDTH);
  } catch {
    return DEFAULT_TASK_SIDEBAR_WIDTH;
  }
}

function saveWidth(width: number) {
  try {
    localStorage.setItem(
      TODO_SIDEBAR_WIDTH_KEY,
      String(clampTaskSidebarWidth(width, MAX_TODO_SIDEBAR_WIDTH)),
    );
  } catch {
    // Storage can be unavailable in private modes.
  }
}

function filterTodos(
  todos: readonly TodoItem[],
  query: string,
  statusLabel: (status: TodoStatus) => string,
): TodoItem[] {
  const needle = query.trim().toLowerCase();
  if (!needle) return [...todos];
  return todos.filter((todo) => {
    const parts = [todo.content, todo.status, statusLabel(todo.status)];
    return parts.some((part) => part.toLowerCase().includes(needle));
  });
}

/**
 * Task-preview left rail: the worker's latest `todo_write` checklist, using
 * the same chrome as the main-agent task list.
 */
export function TodoSidebar({ todos }: { todos: TodoItem[] }) {
  const { t } = useLocale();
  const [query, setQuery] = useState("");
  const [width, setWidth] = useState(detectWidth);
  const [dragging, setDragging] = useState(false);
  const sidebarRef = useRef<HTMLElement>(null);
  const dragRef = useRef<{ left: number; max: number } | null>(null);
  const latestWidthRef = useRef(width);
  const inProgress = todos.filter((item) => item.status === "in_progress").length;
  const visible = useMemo(
    () =>
      filterTodos(todos, query, (status) => t(STATUS_LABEL[status])),
    [todos, query, t],
  );
  const searching = query.trim().length > 0;

  useLayoutEffect(() => {
    latestWidthRef.current = width;
  }, [width]);

  const commitWidth = (next: number) => {
    const clamped = clampTaskSidebarWidth(next, MAX_TODO_SIDEBAR_WIDTH);
    latestWidthRef.current = clamped;
    setWidth(clamped);
    saveWidth(clamped);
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
      max: Math.max(
        MIN_TASK_SIDEBAR_WIDTH,
        Math.min(MAX_TODO_SIDEBAR_WIDTH, bodyWidth - CHAT_PANE_MIN),
      ),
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
    saveWidth(latestWidthRef.current);
  };

  const onKeyDown = (event: KeyboardEvent<HTMLDivElement>) => {
    const next = taskSidebarWidthForKey(width, event.key);
    if (next === null) return;
    event.preventDefault();
    commitWidth(Math.min(next, MAX_TODO_SIDEBAR_WIDTH));
  };

  return (
    <aside
      ref={sidebarRef}
      className="task-sidebar task-preview-todo"
      id="todo-sidebar"
      aria-label={t("todolist.title")}
      data-dragging={dragging || undefined}
      style={{ width }}
    >
      <header className="task-sidebar-head">
        <ListChecks size={14} strokeWidth={1.75} aria-hidden="true" />
        <span className="task-sidebar-title">{t("todolist.title")}</span>
        {inProgress > 0 ? (
          <span className="task-sidebar-count">
            {t("todolist.inProgress", { count: inProgress })}
          </span>
        ) : todos.length > 0 ? (
          <span className="task-sidebar-count">
            {t("todolist.count", { count: todos.length })}
          </span>
        ) : null}
      </header>
      {todos.length > 0 || searching ? (
        <label className="task-sidebar-search">
          <Search size={14} strokeWidth={1.8} aria-hidden="true" />
          <input
            type="text"
            autoComplete="off"
            spellCheck={false}
            value={query}
            onChange={(event) => setQuery(event.target.value)}
            placeholder={t("todolist.searchPlaceholder")}
            aria-label={t("todolist.search")}
          />
        </label>
      ) : null}
      {todos.length === 0 ? (
        <div className="task-sidebar-empty">
          <ListChecks size={22} strokeWidth={1.5} aria-hidden="true" />
          <div className="task-sidebar-empty-title">{t("todolist.empty")}</div>
          <p className="task-sidebar-empty-hint">{t("todolist.emptyHint")}</p>
        </div>
      ) : visible.length === 0 ? (
        <div className="task-sidebar-empty" role="status">
          <Search size={22} strokeWidth={1.5} aria-hidden="true" />
          <div className="task-sidebar-empty-title">{t("todolist.noMatches")}</div>
        </div>
      ) : (
        <ul className="task-sidebar-rows">
          {visible.map((todo) => (
            <li key={todo.id} className="task-list-row" data-status={todo.status}>
              <div
                className="task-list-item task-sidebar-item"
                data-status={todo.status}
              >
                <TodoMark status={todo.status} />
                <span className="task-sidebar-copy">
                  <span className="task-list-text task-list-text-wrap">
                    {todo.content}
                  </span>
                  <span className="task-sidebar-meta">
                    {t(STATUS_LABEL[todo.status])}
                  </span>
                </span>
              </div>
            </li>
          ))}
        </ul>
      )}
      <div
        className="task-sidebar-resizer"
        role="separator"
        aria-orientation="vertical"
        aria-label={t("todolist.resizer")}
        aria-valuemin={MIN_TASK_SIDEBAR_WIDTH}
        aria-valuemax={MAX_TODO_SIDEBAR_WIDTH}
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
