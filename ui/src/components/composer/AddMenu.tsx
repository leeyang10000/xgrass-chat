import { useCallback, useRef, useState, type ReactNode } from "react";
import { File, Folder, Plus } from "lucide-react";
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
  const [open, setOpen] = useState(false);
  const root = useRef<HTMLDivElement>(null);
  const close = useCallback(() => setOpen(false), []);
  useDismiss(open, root, close);

  return (
    <div className="add-menu-wrap" ref={root}>
      <button
        type="button"
        className="composer-icon-button"
        aria-label="添加"
        title="添加"
        aria-haspopup="menu"
        aria-expanded={open}
        onClick={() => setOpen((value) => !value)}
      >
        <Plus size={18} strokeWidth={1.75} aria-hidden="true" />
      </button>

      {open ? (
        <div className="composer-pop add-menu" role="menu" aria-label="添加">
          <button
            type="button"
            role="menuitem"
            className="composer-menu-item"
            onClick={() => {
              close();
              onAddFiles();
            }}
          >
            <File size={14} strokeWidth={1.75} aria-hidden="true" />
            <span>添加文件</span>
          </button>
          {onEditWorkdir ? (
            <button
              type="button"
              role="menuitem"
              className="composer-menu-item"
              onClick={() => {
                close();
                onEditWorkdir();
              }}
            >
              <Folder size={14} strokeWidth={1.75} aria-hidden="true" />
              <span>工作目录</span>
            </button>
          ) : null}
        </div>
      ) : null}
      {extra}
    </div>
  );
}
