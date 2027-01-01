import { useEffect, useId, useRef, useState } from "react";
import type { ApprovalAsk } from "../types";
import { useLocale } from "../lib/locale";

export type ApprovalPending = {
  title: string;
  hint: string;
  actionLabel: string;
  onOpen: () => void;
};

/**
 * Shared approval card mounted exactly once (lead composer or the owning
 * task composer). Other surfaces show {@link ApprovalPendingEntry} instead.
 * Remembered application approval is opt-in through the checkbox; system
 * input and sandbox requests are never offered persistence. Requests are
 * settled by idempotent request id in App.tsx.
 */
export function ApprovalCard({
  approval,
  onAnswer,
}: {
  approval: ApprovalAsk;
  onAnswer: (allowed: boolean, always?: boolean) => void;
}) {
  const { t } = useLocale();
  const card = useRef<HTMLDivElement>(null);
  const rememberId = useId();
  const [remember, setRemember] = useState(false);

  useEffect(() => {
    setRemember(false);
  }, [approval.requestId]);

  useEffect(() => {
    const previous =
      document.activeElement instanceof HTMLElement
        ? document.activeElement
        : null;
    card.current?.focus({ preventScroll: true });
    return () => {
      // Withdrawal, timeout and task stop all unmount the card without an
      // answer. Return focus to the control that opened it when focus was not
      // deliberately moved elsewhere.
      const active = document.activeElement;
      const insideCard =
        active === null ||
        active === document.body ||
        (card.current?.contains(active) ?? false);
      if (insideCard && previous?.isConnected) {
        previous.focus({ preventScroll: true });
      }
    };
  }, [approval.requestId]);

  const allowLabel =
    approval.rememberable && remember
      ? t("approval.alwaysAllowThisApp")
      : t("approval.allowOnce");

  return (
    <div
      ref={card}
      className="approval-card"
      role="alertdialog"
      aria-modal="true"
      aria-label={t("approval.waiting")}
      tabIndex={0}
      onKeyDown={(event) => {
        if (event.key === "Enter") {
          if (event.target !== card.current) return;
          event.preventDefault();
          onAnswer(true);
        } else if (event.key === "Escape") {
          event.preventDefault();
          onAnswer(false);
        }
      }}
    >
      <div className="approval-head">
        <span className="approval-badge">{t("approval.waiting")}</span>
        <span className="approval-tool">{approval.toolName}</span>
      </div>
      <div className="approval-meta">
        <span className="approval-permission">
          {t("approval.requestPermission", { permissions: approval.permissions })}
        </span>
        {approval.justification ? (
          <span className="approval-reason">{approval.justification}</span>
        ) : null}
      </div>
      {approval.command ? (
        <pre className="approval-command">{approval.command}</pre>
      ) : null}
      <div className="approval-actions">
        {approval.rememberable ? (
          <label className="approval-remember" htmlFor={rememberId}>
            <input
              id={rememberId}
              type="checkbox"
              checked={remember}
              onChange={(event) => setRemember(event.target.checked)}
            />
            <span>{t("approval.rememberThisApp")}</span>
          </label>
        ) : (
          <span className="approval-nopersist">{t("approval.oneTimeOnly")}</span>
        )}
        <div className="approval-buttons">
          <button
            type="button"
            className="approval-deny"
            onClick={() => onAnswer(false)}
          >
            {t("approval.deny")}
          </button>
          <button
            type="button"
            className="approval-allow"
            onClick={() => onAnswer(true, remember)}
          >
            {allowLabel}
          </button>
        </div>
      </div>
    </div>
  );
}

/** Compact entry that opens the owning surface instead of a second card. */
export function ApprovalPendingEntry({ pending }: { pending: ApprovalPending }) {
  const { t } = useLocale();
  return (
    <div className="approval-pending" role="status">
      <div className="approval-head">
        <span className="approval-badge">{t("approval.waiting")}</span>
        <span className="approval-tool">{pending.title}</span>
      </div>
      <p className="approval-pending-hint">{pending.hint}</p>
      <div className="approval-actions">
        <button
          type="button"
          className="approval-allow"
          onClick={pending.onOpen}
        >
          {pending.actionLabel}
        </button>
      </div>
    </div>
  );
}
