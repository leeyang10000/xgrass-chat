import { useCallback, useRef, useState } from "react";
import { Crop, File, ListTodo, Plus } from "lucide-react";
import { useLocale } from "../../lib/locale";
import { useDismiss } from "./useDismiss";

/** The composer's round + button and its file / screenshot / plan menu. */
export function AddMenu({
  onAddFiles,
  onAddScreenshot,
  onAddPlan,
}: {
  onAddFiles: () => void;
  onAddScreenshot?: () => void;
  onAddPlan: () => void;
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
          <div className="add-menu-head">{t("composer.add")}</div>
          <button
            type="button"
            role="menuitem"
            className="composer-menu-item add-menu-item"
            onMouseDown={(event) => {
              event.preventDefault();
              event.stopPropagation();
            }}
            onClick={() => {
              close();
              onAddFiles();
            }}
          >
            <File size={15} strokeWidth={1.75} aria-hidden="true" />
            <span className="add-menu-name">{t("composer.menuFile")}</span>
            <span className="add-menu-id">file</span>
            <span className="add-menu-desc">{t("composer.menuFileHint")}</span>
          </button>
          {onAddScreenshot ? (
            <button
              type="button"
              role="menuitem"
              className="composer-menu-item add-menu-item"
              onMouseDown={(event) => {
                event.preventDefault();
                event.stopPropagation();
              }}
              onClick={() => {
                close();
                onAddScreenshot();
              }}
            >
              <Crop size={15} strokeWidth={1.75} aria-hidden="true" />
              <span className="add-menu-name">{t("composer.menuScreenshot")}</span>
              <span className="add-menu-id">screenshot</span>
              <span className="add-menu-desc">{t("composer.menuScreenshotHint")}</span>
            </button>
          ) : null}
          <button
            type="button"
            role="menuitem"
            className="composer-menu-item add-menu-item"
            onMouseDown={(event) => {
              event.preventDefault();
              event.stopPropagation();
            }}
            onClick={() => {
              close();
              onAddPlan();
            }}
          >
            <ListTodo size={15} strokeWidth={1.75} aria-hidden="true" />
            <span className="add-menu-name">{t("composer.menuPlan")}</span>
            <span className="add-menu-id">plan</span>
            <span className="add-menu-desc">{t("composer.menuPlanHint")}</span>
          </button>
        </div>
      ) : null}
    </div>
  );
}
