import type { TaskMentionRef } from "../lib/taskMentions";
import { taskStatusKey } from "../lib/taskStatus";
import { useLocale } from "../lib/locale";
import { useOpenTaskMention } from "./TaskMention";

function headerStatus(status: string): string {
  if (status === "aborted") return "interrupted";
  return status || "completed";
}

/** Status pill + clickable task id · agent, shrink-wrapped above the reply. */
export function TurnTaskHeaders({
  tasks,
}: {
  tasks: readonly TaskMentionRef[];
}) {
  if (tasks.length === 0) return null;
  return (
    <div className="turn-task-list">
      {tasks.map((task) => (
        <TurnTaskHeader key={task.taskId} task={task} />
      ))}
    </div>
  );
}

function TurnTaskHeader({ task }: { task: TaskMentionRef }) {
  const { t } = useLocale();
  const onOpen = useOpenTaskMention();
  const status = headerStatus(task.status);
  const label = task.subAgentName
    ? t("task.mention", { id: task.taskId, name: task.subAgentName })
    : t("task.mentionId", { id: task.taskId });
  return (
    <div className="turn-task">
      <span className="turn-task-status" data-status={status} role="status">
        {t(taskStatusKey(status))}
      </span>
      <button
        type="button"
        className="turn-task-ref"
        title={task.task || label}
        aria-label={t("task.mentionOpen", { label })}
        onClick={() => onOpen(task)}
      >
        <span className="turn-task-id">{t("task.mentionId", { id: task.taskId })}</span>
        {task.subAgentName ? (
          <>
            <span className="turn-task-dot" aria-hidden="true">
              ·
            </span>
            <span className="turn-task-agent">{task.subAgentName}</span>
          </>
        ) : null}
      </button>
    </div>
  );
}
