import { useState } from "react";
import { createPortal } from "react-dom";
import { Bot } from "lucide-react";
import type { TaskCard as TaskCardModel } from "../types";
import { useLocale } from "../lib/locale";
import { taskStatusKey, isLiveTaskStatus } from "../lib/taskStatus";
import { transport } from "../transport";
import { TaskPreview } from "./TaskPreview";

/**
 * One dispatched task, shaped like a plan file card. The compact row shows
 * only the task title and current status; the execution transcript opens in a
 * dedicated overlay instead of expanding nested tool rows in the main chat.
 *
 * A live task also offers `中断` before `打开`. The interrupt is confirmed in
 * the same overlay the MCP delete flow uses and then goes through the backend
 * `onInterrupt` policy, so it never fires from a stray click on the card.
 */
export function TaskCard({ card }: { card: TaskCardModel }) {
  const { t } = useLocale();
  const [open, setOpen] = useState(false);
  const [confirming, setConfirming] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const taskText = card.task.trim();
  const title = taskText ? `#${card.taskId} ${taskText}` : `#${card.taskId}`;
  const live = isLiveTaskStatus(card.status);

  const confirmInterrupt = async () => {
    if (busy) return;
    setBusy(true);
    setError("");
    try {
      await transport.interruptSubagent(card.subAgentId);
      setConfirming(false);
    } catch (interruptError) {
      setError((interruptError as Error)?.message || String(interruptError));
    } finally {
      setBusy(false);
    }
  };

  return (
    <>
      <div
        className="plan-file-card task-card"
        data-status={card.status}
        data-live={live || undefined}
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
            <span className="plan-file-meta">
              {card.subAgentName} · {t(taskStatusKey(card.status))}
              {card.capabilityActive && card.capability === "cua"
                ? ` · ${t("task.cuaActive")}${
                    card.capabilityApp ? ` (${card.capabilityApp})` : ""
                  }`
                : ""}
            </span>
          </span>
        </button>
        {card.capabilityActive && card.capability === "cua" ? (
          <button
            type="button"
            className="task-card-interrupt"
            title={t("task.cuaStopHint")}
            onClick={(event) => {
              event.stopPropagation();
              setError("");
              setConfirming(true);
            }}
          >
            {t("task.cuaStop")}
          </button>
        ) : null}
        {live ? (
          <button
            type="button"
            className="task-card-interrupt"
            title={t("task.interruptPrompt", { title })}
            onClick={(event) => {
              event.stopPropagation();
              setError("");
              setConfirming(true);
            }}
          >
            {t("task.interrupt")}
          </button>
        ) : null}
        <button
          type="button"
          className="plan-file-open"
          onClick={() => setOpen(true)}
        >
          {t("task.open")}
        </button>
      </div>
      {open ? (
        <TaskPreview taskId={card.taskId} onClose={() => setOpen(false)} />
      ) : null}
      {confirming
        ? createPortal(
            <div
              className="dialog-overlay settings-confirm-overlay"
              onMouseDown={(event) => {
                if (event.target === event.currentTarget) setConfirming(false);
              }}
            >
              <div
                className="dialog-card settings-confirm-card"
                role="alertdialog"
                aria-modal="true"
                aria-label={t("task.interrupt")}
                onMouseDown={(event) => event.stopPropagation()}
              >
                <p className="settings-confirm-text">
                  {t("task.interruptPrompt", { title })}
                </p>
                {error ? <div className="settings-error">{error}</div> : null}
                <div className="settings-actions settings-confirm-actions">
                  <button
                    type="button"
                    className="settings-cancel"
                    autoFocus
                    disabled={busy}
                    onClick={() => setConfirming(false)}
                  >
                    {t("common.cancel")}
                  </button>
                  <button
                    type="button"
                    className="settings-save settings-confirm-delete"
                    disabled={busy}
                    onClick={() => void confirmInterrupt()}
                  >
                    {busy ? t("task.interrupting") : t("task.confirmInterrupt")}
                  </button>
                </div>
              </div>
            </div>,
            document.body,
          )
        : null}
    </>
  );
}
