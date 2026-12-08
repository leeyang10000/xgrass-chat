import { useCallback, useRef, useState } from "react";
import {
  Check,
  ChevronDown,
  Infinity as InfinityIcon,
  ListTodo,
} from "lucide-react";
import type { PlanModeState } from "../../types";
import { useLocale } from "../../lib/locale";
import { useDismiss } from "./useDismiss";

/**
 * Cursor-style Agent / Plan seat in the composer toolbar. Idle switches apply
 * immediately; during a run the choice is queued and the chip shows
 * Entering / Leaving until the next step boundary. The menu stays available
 * while busy so the current mode always has an exit.
 */
export function ModePicker({
  mode,
  onChange,
}: {
  mode: PlanModeState;
  onChange: (active: boolean) => void;
}) {
  const { t } = useLocale();
  const [open, setOpen] = useState(false);
  const root = useRef<HTMLDivElement>(null);
  const close = useCallback(() => setOpen(false), []);
  useDismiss(open, root, close);

  const label = mode.pending
    ? mode.active
      ? t("mode.leavingPlan")
      : t("mode.enteringPlan")
    : mode.active
      ? t("mode.plan")
      : t("mode.agent");

  const choose = (active: boolean) => {
    close();
    // Picking the mode that is already active cancels a queued switch.
    if (active !== mode.active || mode.pending) onChange(active);
  };

  return (
    <div className={`mode-picker-wrap${open ? " composer-pop-open" : ""}`} ref={root}>
      <button
        type="button"
        className="mode-picker-trigger"
        data-active={mode.active || undefined}
        data-pending={mode.pending || undefined}
        title={t("mode.switchHint")}
        aria-label={label}
        aria-haspopup="menu"
        aria-expanded={open}
        onClick={() => setOpen((value) => !value)}
      >
        {mode.active ? (
          <ListTodo size={13} strokeWidth={1.9} aria-hidden="true" />
        ) : (
          <InfinityIcon size={13} strokeWidth={1.9} aria-hidden="true" />
        )}
        <span className="mode-picker-label">{label}</span>
        <ChevronDown size={11} strokeWidth={1.75} aria-hidden="true" />
      </button>

      {open ? (
        <div
          className="composer-pop mode-menu"
          role="menu"
          aria-label={t("mode.menu")}
        >
          <button
            type="button"
            role="menuitemradio"
            aria-checked={!mode.active}
            className={`mode-menu-item${!mode.active ? " mode-menu-item-active" : ""}`}
            onMouseDown={(event) => {
              event.preventDefault();
              event.stopPropagation();
            }}
            onClick={() => choose(false)}
          >
            <InfinityIcon size={14} strokeWidth={1.75} aria-hidden="true" />
            <span className="mode-menu-name">{t("mode.agent")}</span>
            <span className="mode-menu-desc">{t("mode.agentHint")}</span>
            {!mode.active ? (
              <Check size={13} strokeWidth={2} aria-hidden="true" />
            ) : null}
          </button>
          <button
            type="button"
            role="menuitemradio"
            aria-checked={mode.active}
            className={`mode-menu-item${mode.active ? " mode-menu-item-active" : ""}`}
            onMouseDown={(event) => {
              event.preventDefault();
              event.stopPropagation();
            }}
            onClick={() => choose(true)}
          >
            <ListTodo size={14} strokeWidth={1.75} aria-hidden="true" />
            <span className="mode-menu-name">{t("mode.plan")}</span>
            <span className="mode-menu-desc">{t("mode.planHint")}</span>
            {mode.active ? (
              <Check size={13} strokeWidth={2} aria-hidden="true" />
            ) : null}
          </button>
        </div>
      ) : null}
    </div>
  );
}
