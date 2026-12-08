import { useCallback, useRef, useState, type ReactNode } from "react";
import { File, Folder, Plus } from "lucide-react";
import { useLocale } from "../../lib/locale";
import { useDismiss } from "./useDismiss";

/** The composer's round + button and its little menu. */
export function AddMenu({
  onAddFiles,
  onEditWorkdir,
  extra,
}: {
  onAddFiles: () => void;
  onEditWorkdir?: () => void;
  extra?: ReactNode;
}) {
  const { t } = useLocale();
  const [open, setOpen] = useState(false);
  const root = useRef<HTMLDivElement>(null);
  const close = useCallback(() => setOpen(false), []);
  useDismiss(open, root, close);

  return (
    <div className={`add-menu-wrap${open ? " composer-pop-open" : ""}`} ref={root}>
      <button
        type="button"
        className="composer-icon-button"
        aria-label={t("composer.add")}
        title={t("composer.add")}
        aria-haspopup="menu"
        aria-expanded={open}
        onClick={() => setOpen((value) => !value)}
      >
        <Plus size={18} strokeWidth={1.75} aria-hidden="true" />
      </button>

      {open ? (
        <div className="composer-pop add-menu" role="menu" aria-label={t("composer.add")}>
          <button
            type="button"
            role="menuitem"
            className="composer-menu-item"
            onMouseDown={(event) => {
              event.preventDefault();
              event.stopPropagation();
            }}
            onClick={() => {
              close();
              onAddFiles();
            }}
          >
            <File size={14} strokeWidth={1.75} aria-hidden="true" />
            <span>{t("composer.addFiles")}</span>
          </button>
          {onEditWorkdir ? (
            <button
              type="button"
              role="menuitem"
              className="composer-menu-item"
              onMouseDown={(event) => {
                event.preventDefault();
                event.stopPropagation();
              }}
              onClick={() => {
                close();
                onEditWorkdir();
              }}
            >
              <Folder size={14} strokeWidth={1.75} aria-hidden="true" />
              <span>{t("workdir.label")}</span>
            </button>
          ) : null}
        </div>
      ) : null}
      {extra}
    </div>
  );
}
