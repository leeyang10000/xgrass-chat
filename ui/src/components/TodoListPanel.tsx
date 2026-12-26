import { useState } from "react";
import { Check, ChevronDown, ListChecks, X } from "lucide-react";
import type { TodoItem, TodoStatus } from "../types";
import { useLocale } from "../lib/locale";

/**
 * One status glyph, ported from deepseek-harness `StateDot`: a breathing ring
 * while in progress, a neutral solid dot when pending, a green dot when done.
 */
export function TodoMark({ status }: { status: TodoStatus }) {
  if (status === "in_progress") {
    return (
      <span className="task-list-mark todo-spinner" aria-hidden="true">
        <span className="todo-spinner-track" />
        <span className="todo-spinner-rotor">
          <span className="todo-spinner-clip" data-side="left">
            <span className="todo-spinner-arc" />
          </span>
          <span className="todo-spinner-clip" data-side="right">
            <span className="todo-spinner-arc" />
          </span>
        </span>
      </span>
    );
  }
  if (status === "cancelled") {
    return (
      <X
        className="task-list-mark task-list-cancelled"
        size={14}
        strokeWidth={2}
        aria-hidden="true"
      />
    );
  }
  return (
    <span
      className="task-list-mark todo-dot"
      data-state={status === "completed" ? "done" : "idle"}
      aria-hidden="true"
    />
  );
}

/**
 * A sub-agent's own to-do checklist, shown in its task popup. Same collapsible
 * panel shape as the main agent's task list, but it lists every item.
 */
export function TodoListPanel({ todos }: { todos: TodoItem[] }) {
  const { t } = useLocale();
  const [open, setOpen] = useState(true);
  const count = (status: TodoStatus) =>
    todos.filter((item) => item.status === status).length;
  const unknownCount = todos.filter(
    (item) =>
      item.status !== "completed" &&
      item.status !== "in_progress" &&
      item.status !== "pending" &&
      item.status !== "cancelled",
  ).length;
  // Same order and separator as deepseek-harness: done, active, pending,
  // cancelled, unknown. En spaces (U+2002) because HTML collapses ASCII runs.
  const summary = (
    [
      ["completed", "todolist.completed"],
      ["in_progress", "todolist.inProgress"],
      ["pending", "todolist.pending"],
      ["cancelled", "todolist.cancelled"],
    ] as const
  )
    .map(([status, key]) => {
      const n = count(status);
      return n > 0 ? t(key, { count: n }) : "";
    })
    .filter(Boolean)
    .concat(unknownCount > 0 ? [t("todolist.unknown", { count: unknownCount })] : [])
    .join("\u2002·\u2002");

  return (
    <section className="queue-panel task-list-panel" aria-label={t("todolist.title")}>
      <button
        type="button"
        className="queue-head"
        aria-expanded={open}
        onClick={() => setOpen((value) => !value)}
      >
        <ListChecks
          size={14}
          strokeWidth={1.75}
          aria-hidden="true"
          className="queue-head-icon"
        />
        <span className="queue-title">{t("todolist.title")}</span>
        <span className="task-list-count">{summary}</span>
        <ChevronDown
          size={14}
          strokeWidth={1.75}
          aria-hidden="true"
          className={`queue-chevron${open ? " queue-chevron-open" : ""}`}
        />
      </button>
      {open ? (
        <ul className="task-list-rows">
          {todos.map((todo) => (
            <li className="task-list-row" key={todo.id} data-status={todo.status}>
              <div className="task-list-item">
                <TodoMark status={todo.status} />
                <span className="task-list-text task-list-text-wrap">
                  {todo.content}
                </span>
              </div>
            </li>
          ))}
        </ul>
      ) : null}
    </section>
  );
}