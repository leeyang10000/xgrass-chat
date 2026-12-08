import { useCallback, useRef, useState } from "react";
import { Check, CircleCheck, Eye, Pencil } from "lucide-react";
import { useLocale } from "../../lib/locale";
import { useDismiss } from "./useDismiss";

export type Permission = "read-only" | "workspace-write" | "danger-full-access";

const OPTIONS: Array<{
  value: Permission;
  labelKey: string;
  icon: typeof Eye;
}> = [
  { value: "read-only", labelKey: "permission.readOnly", icon: Eye },
  { value: "workspace-write", labelKey: "permission.workspaceWrite", icon: Pencil },
  { value: "danger-full-access", labelKey: "permission.fullAccess", icon: CircleCheck },
];

/** The composer's file-policy chip: the current DSH access mode and its menu. */
export function PermissionChip({
  value,
  busy,
  onChange,
}: {
  value: Permission;
  busy: boolean;
  onChange: (value: Permission) => Promise<boolean>;
}) {
  const { t } = useLocale();
  const [open, setOpen] = useState(false);
  const [saving, setSaving] = useState<Permission | null>(null);
  const root = useRef<HTMLDivElement>(null);
  const close = useCallback(() => setOpen(false), []);
  useDismiss(open, root, close);

  const current = OPTIONS.find((option) => option.value === value) ?? OPTIONS[1];
  const currentLabel = t(current.labelKey);
  const Icon = current.icon;
  const disabled = busy || saving !== null;

  const pick = async (next: Permission) => {
    if (disabled) return;
    if (next === value) {
      close();
      return;
    }
    setSaving(next);
    const ok = await onChange(next);
    setSaving(null);
    if (ok) close();
  };

  return (
    <div
      className={`workdir-chip-wrap permission-chip-wrap${open ? " composer-pop-open" : ""}`}
      ref={root}
    >
      {open ? (
        <div
          className="composer-pop add-menu permission-menu"
          role="menu"
          aria-label={t("permission.menu")}
        >
          {OPTIONS.map((option) => {
            const OptionIcon = option.icon;
            const active = option.value === value;
            return (
              <button
                key={option.value}
                type="button"
                role="menuitemradio"
                aria-checked={active}
                className="composer-menu-item"
                disabled={disabled}
                onMouseDown={(event) => {
                  // Keep the button mounted until its click fires; the
                  // document-level dismiss listener runs on mousedown.
                  event.preventDefault();
                  event.stopPropagation();
                }}
                onClick={() => void pick(option.value)}
              >
                <OptionIcon size={14} strokeWidth={1.75} aria-hidden="true" />
                <span>{t(option.labelKey)}</span>
                {saving === option.value ? (
                  <span className="composer-menu-busy">{t("common.saving")}</span>
                ) : active ? (
                  <Check
                    size={13}
                    strokeWidth={2}
                    className="composer-menu-check"
                    aria-hidden="true"
                  />
                ) : null}
              </button>
            );
          })}
        </div>
      ) : null}

      <button
        type="button"
        className="workdir-chip permission-chip"
        title={t("permission.current", { mode: currentLabel })}
        aria-label={t("permission.current", { mode: currentLabel })}
        aria-haspopup="menu"
        aria-expanded={open}
        disabled={disabled}
        onClick={() => setOpen((open) => !open)}
      >
        <Icon size={13} strokeWidth={1.75} aria-hidden="true" />
        <span className="workdir-label">{currentLabel}</span>
      </button>
    </div>
  );
}
