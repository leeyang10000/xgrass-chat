import { useEffect, useRef, useState } from "react";
import { Folder } from "lucide-react";
import { useLocale } from "../../lib/locale";
import type { Translator } from "../../locale/translate";
import { useDismiss } from "./useDismiss";

/** The folder chip under the composer; clicking it opens a tiny inline path editor. */
export function WorkdirChip({
  workdir,
  open,
  onOpenChange,
  onSave,
  chip = true,
}: {
  workdir: string;
  open: boolean;
  onOpenChange: (open: boolean) => void;
  onSave: (workdir: string) => Promise<void>;
  /** When false only the inline editor is rendered; the + menu anchors it. */
  chip?: boolean;
}) {
  const { t } = useLocale();
  const root = useRef<HTMLDivElement>(null);
  const input = useRef<HTMLInputElement>(null);
  const [draft, setDraft] = useState(workdir);
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState("");

  useEffect(() => {
    if (!open) return;
    setDraft(workdir);
    setError("");
    const timer = window.setTimeout(() => {
      input.current?.focus();
      input.current?.select();
    }, 0);
    return () => window.clearTimeout(timer);
  }, [open, workdir]);

  const close = () => {
    if (saving) return;
    onOpenChange(false);
  };
  useDismiss(open, root, close);

  const commit = async () => {
    const next = draft.trim();
    if (saving || !next) return;
    if (next === workdir) {
      onOpenChange(false);
      return;
    }
    setSaving(true);
    setError("");
    try {
      await onSave(next);
      onOpenChange(false);
    } catch (saveError) {
      setError((saveError as Error).message || String(saveError));
    } finally {
      setSaving(false);
    }
  };

  if (!chip && !open) return null;

  const editor = open ? (
    <form
      className="composer-pop workdir-editor"
      onSubmit={(event) => {
        event.preventDefault();
        void commit();
      }}
    >
      <input
        ref={input}
        value={draft}
        placeholder={t("workdir.placeholder")}
        autoComplete="off"
        spellCheck={false}
        aria-label={t("workdir.label")}
        onChange={(event) => setDraft(event.target.value)}
        onKeyDown={(event) => {
          if (event.key === "Escape") {
            event.preventDefault();
            close();
          }
        }}
      />
      {error ? <div className="workdir-error">{error}</div> : null}
      <div className="workdir-editor-actions">
        <span className="workdir-hint">{t("workdir.hint")}</span>
        <button
          type="submit"
          className="workdir-save"
          disabled={saving || !draft.trim()}
        >
          {saving ? t("common.saving") : t("common.save")}
        </button>
      </div>
    </form>
  ) : null;

  return (
    <div className="workdir-chip-wrap" ref={root}>
      {editor}
      {chip ? (
        <button
          type="button"
          className={`workdir-chip${workdir ? "" : " workdir-chip-empty"}`}
          title={workdir || t("workdir.set")}
          aria-haspopup="dialog"
          aria-expanded={open}
          onClick={() => onOpenChange(!open)}
        >
          <Folder size={13} strokeWidth={1.75} aria-hidden="true" />
          <span className="workdir-label">{shortenWorkdir(workdir, t)}</span>
        </button>
      ) : null}
    </div>
  );
}

const SEPARATOR = /[\\/]/;

/** Keep the last two segments of a long path, like `D:\…\agents\workspace`. */
function shortenWorkdir(path: string, t: Translator): string {
  if (!path) return t("workdir.set");
  const normalized = path.replace(/[\\/]+$/, "");
  if (normalized.length <= 30) return normalized;
  const separator = path.includes("\\") ? "\\" : "/";
  const parts = normalized.split(SEPARATOR).filter(Boolean);
  if (parts.length <= 2) return normalized;
  const [head] = parts;
  const prefix = /^[A-Za-z]:$/.test(head) ? `${head}${separator}…` : `…`;
  return `${prefix}${separator}${parts.slice(-2).join(separator)}`;
}
