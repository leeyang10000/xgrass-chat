import { useState } from "react";
import { Bot } from "lucide-react";
import type { TaskReportCard as TaskReportCardModel } from "../types";
import { useLocale } from "../lib/locale";
import { taskRowTitle } from "../lib/taskTitle";
import { taskStatusKey } from "../lib/taskStatus";
import { TaskPreview } from "./TaskPreview";

/**
 * One completed worker report as a compact one-line row, matching the
 * dispatch `TaskCard`: short title, executor, status and `打开`. The worker's
 * full summary stays in the task detail overlay; the hover title keeps the
 * complete task instruction.
 */
export function TaskReportCard({ card }: { card: TaskReportCardModel }) {
  const { t } = useLocale();
  const [open, setOpen] = useState(false);
  const title = taskRowTitle(card.taskId, card.task, card.shortTitle);
  const failed = card.status === "failed";
  return (
    <>
      <div
        className="plan-file-card task-card task-report-card"
        data-status={card.status}
        data-failed={failed || undefined}
        title={card.task}
      >
        <button
          type="button"
          className="task-card-open"
          aria-label={title}
          onClick={() => setOpen(true)}
        >
          <span className="plan-file-icon" aria-hidden="true">
            <Bot size={20} strokeWidth={1.7} />
          </span>
          <span className="plan-file-body">
            <span className="plan-file-title task-card-title">{title}</span>
            <span className="plan-file-meta" data-failed={failed || undefined}>
              {card.subAgentName} · {t(taskStatusKey(card.status))}
            </span>
          </span>
        </button>
        <button
          type="button"
          className="plan-file-open"
          onClick={() => setOpen(true)}
        >
          {t("task.open")}
        </button>
      </div>
      {open ? (
        <TaskPreview
          taskId={card.taskId}
          hint={{
            task: card.task,
            status: card.status,
            subAgentId: card.subAgentId,
            subAgentName: card.subAgentName,
            classId: card.classId,
            className: card.className,
            sessionId: card.sessionId,
          }}
          onClose={() => setOpen(false)}
        />
      ) : null}
    </>
  );
}
