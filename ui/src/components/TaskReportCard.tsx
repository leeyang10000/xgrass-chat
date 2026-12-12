import { useState } from "react";
import { Bot } from "lucide-react";
import type { TaskReportCard as TaskReportCardModel } from "../types";
import { useLocale } from "../lib/locale";
import { Markdown } from "./Markdown";
import { TaskPreview } from "./TaskPreview";

function statusKey(status: string): string {
  if (status === "pending") return "task.status.pending";
  if (status === "completed") return "task.status.completed";
  if (status === "failed") return "task.status.failed";
  if (status === "waiting_user") return "task.status.waitingUser";
  if (status === "sleeping") return "task.status.sleeping";
  return "task.status.working";
}

/**
 * One completed worker report. Unlike the compact dispatch `TaskCard`, this
 * card keeps the summary inside itself: the header repeats the task info and
 * status, and the body renders the worker's title + markdown. `打开` still
 * opens the existing TaskPreview overlay.
 */
export function TaskReportCard({ card }: { card: TaskReportCardModel }) {
  const { t } = useLocale();
  const [open, setOpen] = useState(false);
  const title = card.task.trim() || `#${card.taskId}`;
  const summary = card.summary.trim();
  const heading = card.title?.trim() ?? "";
  const showHeading =
    Boolean(heading) && !summary.replace(/^#+\s*/, "").startsWith(heading);
  const failed = card.status === "failed";
  return (
    <>
      <article
        className="task-report-card"
        data-status={card.status}
        data-failed={failed || undefined}
      >
        <div className="task-report-head">
          <span className="plan-file-icon" aria-hidden="true">
            <Bot size={20} strokeWidth={1.7} />
          </span>
          <span className="plan-file-body">
            <span className="plan-file-title task-card-title" title={card.task}>
              {title}
            </span>
            <span className="plan-file-meta" data-failed={failed || undefined}>
              {card.subAgentName} · {t(statusKey(card.status))}
            </span>
          </span>
          <button
            type="button"
            className="plan-file-open task-report-open"
            onClick={() => setOpen(true)}
          >
            {t("task.open")}
          </button>
        </div>
        {showHeading || summary ? (
          <div className="task-report-body">
            {showHeading ? (
              <div className="task-report-title">{heading}</div>
            ) : null}
            {summary ? (
              <div className="task-report-summary">
                <Markdown text={card.summary} />
              </div>
            ) : null}
          </div>
        ) : null}
      </article>
      {open ? (
        <TaskPreview taskId={card.taskId} onClose={() => setOpen(false)} />
      ) : null}
    </>
  );
}
