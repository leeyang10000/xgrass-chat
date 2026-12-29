import { useRef, useState } from "react";
import type { RefObject } from "react";
import {
  Check,
  ChevronDown,
  ChevronUp,
  Copy,
  Eye,
  FileCode2,
  FolderOpen,
} from "lucide-react";
import type { WorkspaceChangedFile, WorkspaceChangesSummary } from "../types";
import { useLocale } from "../lib/locale";
import { useClipboardCopy } from "../lib/useClipboardCopy";
import { transport } from "../transport";
import {
  changedFileCount,
  changedLineTotals,
  formatChangeCount,
  resolveWorkspacePath,
  visibleChangedFiles,
} from "../workspace-changes";
import { FileDiff, FileDiffContent } from "./FileDiff";
import { HoverCard } from "./HoverCard";

/** Hover git-diff popover is kept but not shown. Flip to re-enable. */
const SHOW_DIFF_HOVER = false;

/** Hover preview: muted absolute path above the unified diff (no hunk headers). */
function ChangedFilePreview({
  file,
  cwd,
}: {
  file: WorkspaceChangedFile;
  cwd: string;
}) {
  const absolutePath = resolveWorkspacePath(cwd, file.path);
  return (
    <div className="changed-file-preview" data-changes-hover-preview="">
      <div className="changed-file-preview-path" title={absolutePath}>
        {absolutePath}
      </div>
      <FileDiffContent file={file} split={false} hideHunkHeaders />
    </div>
  );
}

function ChangedFileRow({
  file,
  cwd,
  onPreview,
  widthAnchorRef,
}: {
  file: WorkspaceChangedFile;
  cwd: string;
  onPreview: () => void;
  widthAnchorRef?: RefObject<HTMLDivElement | null>;
}) {
  const { t } = useLocale();
  const absolutePath = resolveWorkspacePath(cwd, file.path);
  const { copied, onCopy } = useClipboardCopy(absolutePath);
  const counts =
    file.binary === true ? (
      <span className="changed-muted">{t("changes.binary")}</span>
    ) : file.oversized === true ? (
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
    );
  const row = (
    <>
      <button
        type="button"
        className="changed-file-main"
        title={file.display}
        aria-label={t("changes.viewDiff", { name: file.display })}
        onClick={onPreview}
      >
        <span className="changed-file-path">{file.display}</span>
        <span className="changed-file-counts">{counts}</span>
      </button>
      <span className="changed-file-actions">
        <button
          type="button"
          className="changed-file-action"
          title={t("changes.preview")}
          aria-label={t("changes.preview")}
          onClick={onPreview}
        >
          <Eye size={13} strokeWidth={1.8} aria-hidden="true" />
        </button>
        <button
          type="button"
          className="changed-file-action"
          title={copied ? t("common.copied") : t("changes.copyPath")}
          aria-label={copied ? t("common.copied") : t("changes.copyPath")}
          onClick={onCopy}
        >
          {copied ? (
            <Check size={13} strokeWidth={1.9} aria-hidden="true" />
          ) : (
            <Copy size={13} strokeWidth={1.8} aria-hidden="true" />
          )}
        </button>
        {transport.capabilities().revealLocalPath ? (
          <button
            type="button"
            className="changed-file-action"
            title={t("changes.reveal")}
            aria-label={t("changes.reveal")}
            onClick={() => {
              void transport.revealPath(absolutePath).catch(() => {});
            }}
          >
            <FolderOpen size={13} strokeWidth={1.8} aria-hidden="true" />
          </button>
        ) : null}
      </span>
    </>
  );
  return (
    <li className="changed-file-row">
      <HoverCard
        widthAnchorRef={widthAnchorRef}
        openDelayMs={500}
        disabled={!SHOW_DIFF_HOVER}
        anchor={row}
        content={<ChangedFilePreview file={file} cwd={cwd} />}
      />
    </li>
  );
}

/**
 * One turn's changed-files card: title with changed-file count, aggregate
 * `+added` / `-deleted` totals, a "查看" action, per-file rows (including for a
 * single file), and a fold past four rows.
 */
export function ChangedFiles({
  changes,
}: {
  changes: WorkspaceChangesSummary;
}) {
  const { t } = useLocale();
  const cardRef = useRef<HTMLDivElement>(null);
  const [expanded, setExpanded] = useState(false);
  const [openFile, setOpenFile] = useState<WorkspaceChangedFile | null>(null);
  const files = changes.files || [];
  if (files.length === 0) return null;
  const count = changedFileCount(changes);
  const totals = changedLineTotals(changes);
  const foldable = files.length > 4;
  const rows = visibleChangedFiles(files, expanded);
  const first = files[0];
  const singleFile = count === 1 ? first : undefined;
  const header = (
        <div className="changed-files-head">
          <span className="changed-files-tile" aria-hidden="true">
            <FileCode2 size={18} strokeWidth={1.7} />
          </span>
          <span className="changed-files-titles">
            <span className="changed-files-title">
              {t("changes.title", { count: formatChangeCount(count) })}
            </span>
            <span className="changed-files-stat">
              <span className="changed-added">
                {t("changes.added", { count: formatChangeCount(totals.added) })}
              </span>
              <span className="changed-deleted">
                {t("changes.deleted", { count: formatChangeCount(totals.deleted) })}
              </span>
            </span>
          </span>
          {first ? (
            <button
              type="button"
              className="changed-files-view"
              onClick={() => setOpenFile(first)}
            >
              {t("changes.view")}
            </button>
          ) : null}
        </div>
  );
  return (
    <>
      <div
        ref={cardRef}
        className="changed-files-card"
        data-changed-files
        data-single={count === 1 || undefined}
      >
        {singleFile ? (
          <HoverCard
            widthAnchorRef={cardRef}
            openDelayMs={500}
            disabled={!SHOW_DIFF_HOVER}
            anchor={header}
            content={<ChangedFilePreview file={singleFile} cwd={changes.cwd} />}
          />
        ) : (
          header
        )}
        <ul className="changed-files-list">
          {rows.map((file) => (
            <ChangedFileRow
              key={file.path}
              file={file}
              cwd={changes.cwd}
              widthAnchorRef={cardRef}
              onPreview={() => setOpenFile(file)}
            />
          ))}
        </ul>
        {foldable ? (
          <button
            type="button"
            className="changed-files-toggle"
            aria-expanded={expanded}
            aria-label={
              expanded
                ? t("changes.collapseAria")
                : t("changes.expandAria", { count: String(files.length) })
            }
            onClick={() => setExpanded((value) => !value)}
          >
            <span>
              {expanded
                ? t("changes.collapse")
                : t("changes.all", { count: String(files.length) })}
            </span>
            {expanded ? (
              <ChevronUp size={14} strokeWidth={1.8} aria-hidden="true" />
            ) : (
              <ChevronDown size={14} strokeWidth={1.8} aria-hidden="true" />
            )}
          </button>
        ) : null}
      </div>
      {openFile ? (
        <FileDiff
          file={openFile}
          files={files}
          cwd={changes.cwd}
          onClose={() => setOpenFile(null)}
        />
      ) : null}
    </>
  );
}
