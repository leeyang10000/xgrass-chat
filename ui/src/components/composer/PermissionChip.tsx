import { useCallback, useRef, useState } from "react";
import { Check, CircleCheck, Eye, Pencil } from "lucide-react";
import { useDismiss } from "./useDismiss";

export type Permission = "read-only" | "workspace-write" | "danger-full-access";

const OPTIONS: Array<{
  value: Permission;
  label: string;
  icon: typeof Eye;
}> = [
  { value: "read-only", label: "仅可查看", icon: Eye },
  { value: "workspace-write", label: "工作区内修改", icon: Pencil },
  { value: "danger-full-access", label: "完全权限", icon: CircleCheck },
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
  const [open, setOpen] = useState(false);
  const [saving, setSaving] = useState<Permission | null>(null);
  const root = useRef<HTMLDivElement>(null);
  const close = useCallback(() => setOpen(false), []);
  useDismiss(open, root, close);

  const current = OPTIONS.find((option) => option.value === value) ?? OPTIONS[1];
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
    <div className="workdir-chip-wrap permission-chip-wrap" ref={root}>
      {open ? (
        <div className="composer-pop add-menu permission-menu" role="menu" aria-label="访问模式">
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
                onClick={() => void pick(option.value)}
              >
                <OptionIcon size={14} strokeWidth={1.75} aria-hidden="true" />
                <span>{option.label}</span>
                {saving === option.value ? (
                  <span className="composer-menu-busy">保存中…</span>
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
        title={`访问模式，当前：${current.label}`}
        aria-label={`访问模式，当前：${current.label}`}
        aria-haspopup="menu"
        aria-expanded={open}
        disabled={disabled}
        onClick={() => setOpen((open) => !open)}
      >
        <Icon size={13} strokeWidth={1.75} aria-hidden="true" />
        <span className="workdir-label">{current.label}</span>
      </button>
    </div>
  );
}
