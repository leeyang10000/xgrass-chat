import { useMemo, useState, type ReactNode } from "react";
import { ListChecks, Search } from "lucide-react";
import type { TaskCard } from "../types";
import { formatDateTime, formatExactDateTime } from "../format";
import { filterTaskCards } from "../lib/taskList";
import { useLocale } from "../lib/locale";
import { isRunningTaskStatus, taskListMarkStatus, taskStatusKey } from "../lib/taskStatus";
import { taskRowTitle } from "../lib/taskTitle";
import { TodoMark } from "./TodoListPanel";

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
  const running = tasks.filter((task) => isRunningTaskStatus(task.status)).length;
  const visible = useMemo(
    () => filterTaskCards(tasks, query, (status) => t(taskStatusKey(status))),
    [tasks, query, t],
  );

  return (
    <aside className="task-sidebar" id="task-sidebar" aria-label={t("tasklist.title")}>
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
    </aside>
  );
}
