import { useState } from "react";
import { ChevronDown, ListChecks } from "lucide-react";
import type { TaskCard } from "../types";
import { useLocale } from "../lib/locale";
import { taskRowTitle } from "../lib/taskTitle";
import { TaskPreview } from "./TaskPreview";
import { TodoMark } from "./TodoListPanel";

/**
 * The main agent's task list above the composer. It only lists sub-agent tasks
 * that are running right now; a task leaves the list as soon as it settles.
 * Clicking a row opens the same task popup the transcript card opens.
 */
export function TaskListPanel({ tasks }: { tasks: TaskCard[] }) {
  const { t } = useLocale();
  const [open, setOpen] = useState(true);
  const [preview, setPreview] = useState<TaskCard | null>(null);

  return (
    <>
      <section className="queue-panel task-list-panel" aria-label={t("tasklist.title")}>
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
          <span className="queue-title">{t("tasklist.title")}</span>
          <span className="task-list-count">
            {t("tasklist.running", { count: tasks.length })}
          </span>
          <ChevronDown
            size={14}
            strokeWidth={1.75}
            aria-hidden="true"
            className={`queue-chevron${open ? " queue-chevron-open" : ""}`}
          />
        </button>
        {open ? (
          <ul className="task-list-rows">
            {tasks.map((task) => (
              <li className="task-list-row" key={task.taskId} data-status={task.status}>
                <button
                  type="button"
                  className="task-list-item task-list-item-button"
                  title={task.task}
                  onClick={() => setPreview(task)}
                >
                  <TodoMark status="in_progress" />
                  <span className="task-list-text">
                    {taskRowTitle(task.taskId, task.task, task.title)}
                  </span>
                  <span className="task-list-meta">{task.subAgentName}</span>
                </button>
              </li>
            ))}
          </ul>
        ) : null}
      </section>
      {preview !== null ? (
        <TaskPreview
          key={preview.taskId}
          taskId={preview.taskId}
          hint={{
            task: preview.task,
            status: preview.status,
            subAgentId: preview.subAgentId,
            subAgentName: preview.subAgentName,
            classId: preview.classId,
            className: preview.className,
            sessionId: preview.sessionId,
          }}
          onClose={() => setPreview(null)}
        />
      ) : null}
    </>
  );
}