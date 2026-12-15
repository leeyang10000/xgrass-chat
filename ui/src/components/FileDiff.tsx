import { useEffect, useMemo, useRef } from "react";
import { createPortal } from "react-dom";
import { Check, Copy, FolderOpen, X } from "lucide-react";
import type { WorkspaceChangedFile } from "../types";
import { useLocale } from "../lib/locale";
import { useClipboardCopy } from "../lib/useClipboardCopy";
import { transport } from "../transport";
import {
  cappedDiffRows,
  formatChangeCount,
  MAX_RENDERED_DIFF_LINES,
  resolveWorkspacePath,
} from "../workspace-changes";

/** Ordered line classes for one diff row: add, del, or context. */
function rowClassName(kind: "add" | "del" | "context"): string {
  return kind === "add" ? "diff-row diff-row-add" : kind === "del" ? "diff-row diff-row-del" : "diff-row";
}

/**
 * Compact unified-diff overlay for one changed file. The comparison text is
 * embedded in the summary, so this works for live events and reloaded history
 * without another host round trip.
 */
export function FileDiff({
  file,
  cwd,
  onClose,
}: {
  file: WorkspaceChangedFile;
  cwd?: string;
  onClose: () => void;
}) {
  const { t } = useLocale();
  const absolutePath = resolveWorkspacePath(cwd || "", file.path);
  const { copied, onCopy } = useClipboardCopy(absolutePath);
  const closeRef = useRef<HTMLButtonElement>(null);
  const restoreRef = useRef<HTMLElement | null>(null);
  const onCloseRef = useRef(onClose);
  onCloseRef.current = onClose;

  useEffect(() => {
    restoreRef.current =
      document.activeElement instanceof HTMLElement ? document.activeElement : null;
    closeRef.current?.focus();
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape") {
        event.stopPropagation();
        onCloseRef.current();
      }
    };
    window.addEventListener("keydown", onKeyDown, true);
    return () => {
      window.removeEventListener("keydown", onKeyDown, true);
      restoreRef.current?.focus();
    };
  }, []);

  useEffect(() => {
    const previous = document.body.style.overflow;
    document.body.style.overflow = "hidden";
    return () => {
      document.body.style.overflow = previous;
    };
  }, []);

  const diff = file.diff;
  const capped = useMemo(() => {
    if (!diff || diff.kind !== "text") return { hunks: [], truncated: false };
    return cappedDiffRows(diff.hunks || []);
  }, [diff]);
  const hunks = capped.hunks;
  const truncated = capped.truncated;

  const note = (() => {
    if (!diff) return t("diff.none");
    if (diff.kind === "binary") return t("diff.binary");
    if (diff.kind === "oversized") return t("diff.oversized");
    if (diff.kind !== "text") return t("diff.none");
    if (diff.before === false) return t("diff.created");
    if (diff.after === false) return t("diff.deleted");
    if (!diff.hunks || diff.hunks.length === 0) return t("diff.unchanged");
    return "";
  })();

  return createPortal(
    <div
      className="attachment-preview-overlay"
      onMouseDown={(event) => {
        if (event.target === event.currentTarget) onClose();
      }}
    >
      <div
        className="attachment-preview-card file-diff-card"
        role="dialog"
        aria-modal="true"
        aria-label={file.display}
      >
        <header className="attachment-preview-head file-diff-head">
          <span className="attachment-preview-title file-diff-title" title={file.display}>
            {file.display}
          </span>
          <span className="file-diff-counts">
            {file.binary ? (
              <span className="changed-muted">{t("changes.binary")}</span>
            ) : file.oversized ? (
              <span className="changed-muted">{t("changes.oversized")}</span>
            ) : (
              <>
                <span className="changed-added">
                  {t("changes.added", { count: formatChangeCount(file.added) })}
                </span>
                <span className="changed-deleted">
                  {t("changes.deleted", { count: formatChangeCount(file.deleted) })}
                </span>
              </>
            )}
          </span>
          <button
            type="button"
            className="attachment-preview-action file-diff-action"
            aria-label={t("changes.reveal")}
            title={t("changes.reveal")}
            onClick={() => {
              void transport.revealPath(absolutePath).catch(() => {});
            }}
          >
            <FolderOpen size={14} strokeWidth={1.8} aria-hidden="true" />
          </button>
          <button
            type="button"
            className="attachment-preview-action file-diff-action"
            aria-label={copied ? t("common.copied") : t("changes.copyPath")}
            title={copied ? t("common.copied") : t("changes.copyPath")}
            onClick={onCopy}
          >
            {copied ? (
              <Check size={14} strokeWidth={1.9} aria-hidden="true" />
            ) : (
              <Copy size={14} strokeWidth={1.8} aria-hidden="true" />
            )}
          </button>
          <button
            ref={closeRef}
            type="button"
            className="attachment-preview-close"
            aria-label={t("changes.closeDiff")}
            title={t("common.close")}
            onClick={onClose}
          >
            <X size={15} strokeWidth={1.9} aria-hidden="true" />
          </button>
        </header>
        <div className="file-diff-body">
          {note ? <div className="file-diff-note">{note}</div> : null}
          {diff?.kind === "text" && diff.coarse ? (
            <div className="file-diff-note">{t("diff.coarse")}</div>
          ) : null}
          {truncated ? (
            <div className="file-diff-note">
              {t("diff.truncated", { count: String(MAX_RENDERED_DIFF_LINES) })}
            </div>
          ) : null}
          {diff?.kind === "text"
            ? hunks.map(({ hunk, rows }, hunkIndex) => (
                <section key={hunkIndex} className="file-diff-hunk">
                  <div className="file-diff-hunk-head">
                    {`@@ -${hunk.oldStart},${hunk.oldLines} +${hunk.newStart},${hunk.newLines} @@`}
                  </div>
                  {rows.map((row, rowIndex) => (
                    <div key={rowIndex} className={rowClassName(row.kind)}>
                      <span className="file-diff-no">{row.oldNo ?? ""}</span>
                      <span className="file-diff-no">{row.newNo ?? ""}</span>
                      <span className="file-diff-sign">
                        {row.kind === "add" ? "+" : row.kind === "del" ? "-" : " "}
                      </span>
                      <span className="file-diff-text">{row.text}</span>
                    </div>
                  ))}
                </section>
              ))
            : null}
        </div>
      </div>
    </div>,
    document.body,
  );
}
