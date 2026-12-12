import { useState } from "react";
import { Bot } from "lucide-react";
import type { TaskCard as TaskCardModel } from "../types";
import { useLocale } from "../lib/locale";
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
 * One dispatched task, shaped like a plan file card. The compact row shows
 * only the task title and current status; the execution transcript opens in a
 * dedicated overlay instead of expanding nested tool rows in the main chat.
 */
export function TaskCard({ card }: { card: TaskCardModel }) {
  const { t } = useLocale();
  const [open, setOpen] = useState(false);
  const title = card.task.trim() || `#${card.taskId}`;
  const live = card.status === "pending" || card.status === "running" || card.status === "waiting_user";
  return (
    <>
      <button
        type="button"
        className="plan-file-card task-card"
        data-status={card.status}
        data-live={live || undefined}
        title={card.task}
        onClick={() => setOpen(true)}
      >
        <span className="plan-file-icon" aria-hidden="true">
          <Bot size={20} strokeWidth={1.7} />
        </span>
        <span className="plan-file-body">
          <span className="plan-file-title task-card-title">{title}</span>
          <span className="plan-file-meta">
            {card.subAgentName} · {t(statusKey(card.status))}
          </span>
        </span>
        <span className="plan-file-open">{t("task.open")}</span>
      </button>
      {open ? (
        <TaskPreview taskId={card.taskId} onClose={() => setOpen(false)} />
      ) : null}
    </>
  );
}
