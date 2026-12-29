import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import type { KeyboardEvent as ReactKeyboardEvent, UIEvent } from "react";
import { createPortal } from "react-dom";
import {
  Check,
  ChevronRight,
  Copy,
  FileCode2,
  Folder,
  FolderOpen,
  ListFilter,
  Search,
  X,
} from "lucide-react";
import type { WorkspaceChangedFile, WorkspaceDiffHunk } from "../types";
import { useLocale } from "../lib/locale";
import { useClipboardCopy } from "../lib/useClipboardCopy";
import { transport } from "../transport";
import { dialogPortalTarget, useDialogChrome } from "../lib/useDialogChrome";
import { useDismiss } from "./composer/useDismiss";
import {
  CHANGE_NO_EXTENSION,
  cappedDiffRows,
  changeExtensionCounts,
  changeTree,
  expandedChangeFolders,
  filterChangeTree,
  formatChangeCount,
  MAX_RENDERED_DIFF_LINES,
  resolveWorkspacePath,
  splitRows,
  type ChangeTreeNode,
} from "../workspace-changes";

/** Ordered line classes for one unified diff row: add, del, or context. */
function rowClassName(kind: "add" | "del" | "context"): string {
  return kind === "add" ? "diff-row diff-row-add" : kind === "del" ? "diff-row diff-row-del" : "diff-row";
}

function hunkHeader(hunk: WorkspaceDiffHunk): string {
  return `@@ -${hunk.oldStart},${hunk.oldLines} +${hunk.newStart},${hunk.newLines} @@`;
}

type CappedHunk = { hunk: WorkspaceDiffHunk; rows: ReturnType<typeof cappedDiffRows>["hunks"][number]["rows"] };

function splitRowKind(row: ReturnType<typeof splitRows>[number]): "add" | "del" | "context" {
  return row.left?.kind === "del" ? "del" : row.right?.kind === "add" ? "add" : "context";
}

/**
 * Side-by-side comparison: two columns with their own line numbers, repeated
 * hunk headers, empty cells for unpaired lines, and synced vertical/horizontal
 * scroll. Every line is one fixed-height row so both sides stay aligned.
 */
function SplitColumns({ hunks }: { hunks: CappedHunk[] }) {
  const paired = useMemo(
    () => hunks.map(({ hunk }) => ({ header: hunkHeader(hunk), rows: splitRows(hunk) })),
    [hunks],
  );
  const columns = useRef<Record<"left" | "right", HTMLDivElement | null>>({
    left: null,
    right: null,
  });
  const offsets = useRef({
    left: { scrollLeft: 0, scrollTop: 0 },
    right: { scrollLeft: 0, scrollTop: 0 },
  });
  const follow =
    (side: "left" | "right") => (event: UIEvent<HTMLDivElement>) => {
      const peer = side === "left" ? "right" : "left";
      const other = columns.current[peer];
      if (other === null) return;
      for (const axis of ["scrollLeft", "scrollTop"] as const) {
        const value = event.currentTarget[axis];
        if (offsets.current[side][axis] === value) continue;
        offsets.current[side][axis] = value;
        other[axis] = value;
        // Record the browser-clamped offset so its scroll event cannot pull the source back.
        offsets.current[peer][axis] = other[axis];
      }
    };
  return (
    <div className="file-diff-columns">
      {(["left", "right"] as const).map((side) => (
        <div
          key={side}
          className="file-diff-column"
          data-diff-side={side}
          ref={(element) => {
            columns.current[side] = element;
          }}
          onScroll={follow(side)}
        >
          {paired.map((hunk, position) => (
            <section key={position} className="file-diff-hunk">
              <div className="file-diff-hunk-head">{hunk.header}</div>
              {hunk.rows.map((row, at) => {
                const cell = row[side];
                const kind = splitRowKind(row);
                const cellKind = cell?.kind ?? "empty";
                return (
                  <div
                    key={at}
                    className={`diff-split-line diff-cell-${cellKind} diff-line-${kind}`}
                    data-diff-line={kind}
                  >
                    <span className="file-diff-no">{cell?.no ?? ""}</span>
                    <span className="file-diff-text">{cell?.text ?? ""}</span>
                  </div>
                );
              })}
            </section>
          ))}
        </div>
      ))}
    </div>
  );
}

/**
 * The diff body shared by the full overlay and changed-file hover previews.
 * Defaults to split for the overlay; add-only and delete-only files stay
 * unified, matching DSH. `hideHunkHeaders` is used by the compact hover card.
 */
export function FileDiffContent({
  file,
  split = true,
  hideHunkHeaders = false,
}: {
  file: WorkspaceChangedFile;
  split?: boolean;
  hideHunkHeaders?: boolean;
}) {
  const { t } = useLocale();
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

  const hasAdditions = hunks.some(({ rows }) => rows.some((row) => row.kind === "add"));
  const hasDeletions = hunks.some(({ rows }) => rows.some((row) => row.kind === "del"));
  const useSplit = split && hasAdditions === hasDeletions;

  const notes = (
    <>
      {note ? <div className="file-diff-note">{note}</div> : null}
      {diff?.kind === "text" && diff.coarse ? (
        <div className="file-diff-note">{t("diff.coarse")}</div>
      ) : null}
      {truncated ? (
        <div className="file-diff-note">
          {t("diff.truncated", { count: String(MAX_RENDERED_DIFF_LINES) })}
        </div>
      ) : null}
    </>
  );

  if (diff?.kind !== "text") {
    return (
      <div className="file-diff-content" data-diff-view="unified">
        {notes}
      </div>
    );
  }

  if (useSplit) {
    return (
      <div className="file-diff-content" data-diff-view="split">
        {notes}
        <SplitColumns hunks={hunks} />
      </div>
    );
  }

  return (
    <div className="file-diff-content" data-diff-view="unified">
      {notes}
      {hunks.map(({ hunk, rows }, hunkIndex) => (
        <section key={hunkIndex} className="file-diff-hunk">
          {hideHunkHeaders ? null : (
            <div className="file-diff-hunk-head">{hunkHeader(hunk)}</div>
          )}
          {rows.map((row, rowIndex) => (
            <div key={rowIndex} className={rowClassName(row.kind)}>
              <span className="file-diff-no">{row.oldNo ?? ""}</span>
              <span className="file-diff-no">{row.newNo ?? ""}</span>
              <span className="file-diff-sign">
                {row.kind === "add" ? "+" : row.kind === "del" ? "-" : " "}
              </span>
              <span className="file-diff-text">{row.text || " "}</span>
            </div>
          ))}
        </section>
      ))}
    </div>
  );
}

function fileStatus(file: WorkspaceChangedFile): "add" | "del" | "edit" {
  const created = file.diff?.before === false;
  const deleted = file.diff?.after === false;
  if (created && !deleted) return "add";
  if (deleted && !created) return "del";
  if ((file.added || 0) > 0 && (file.deleted || 0) === 0) return "add";
  if ((file.deleted || 0) > 0 && (file.added || 0) === 0) return "del";
  return "edit";
}

function ChangeTreeRows({
  nodes,
  depth,
  selectedPath,
  openFolders,
  onToggleFolder,
  onSelect,
}: {
  nodes: readonly ChangeTreeNode[];
  depth: number;
  selectedPath: string;
  openFolders: ReadonlySet<string>;
  onToggleFolder: (path: string) => void;
  onSelect: (file: WorkspaceChangedFile) => void;
}) {
  return (
    <>
      {nodes.map((node) => {
        if (node.kind === "folder") {
          const open = openFolders.has(node.path);
          return (
            <li key={`dir:${node.path}`}>
              <button
                type="button"
                className="file-diff-tree-row"
                style={{ paddingLeft: 8 + depth * 12 }}
                aria-expanded={open}
                onClick={() => onToggleFolder(node.path)}
              >
                <ChevronRight
                  className={`file-diff-tree-chevron${open ? " is-open" : ""}`}
                  size={12}
                  strokeWidth={2}
                  aria-hidden="true"
                />
                <Folder
                  className="file-diff-tree-folder"
                  size={14}
                  strokeWidth={1.7}
                  aria-hidden="true"
                />
                <span className="file-diff-tree-name">{node.name}</span>
              </button>
              {open ? (
                <ul className="file-diff-tree-list">
                  <ChangeTreeRows
                    nodes={node.children}
                    depth={depth + 1}
                    selectedPath={selectedPath}
                    openFolders={openFolders}
                    onToggleFolder={onToggleFolder}
                    onSelect={onSelect}
                  />
                </ul>
              ) : null}
            </li>
          );
        }
        const selected = node.path === selectedPath;
        const status = fileStatus(node.file);
        return (
          <li key={node.path}>
            <button
              type="button"
              className="file-diff-tree-row"
              data-selected={selected || undefined}
              data-status={status}
              style={{ paddingLeft: 8 + depth * 12 }}
              aria-current={selected ? "true" : undefined}
              onClick={() => onSelect(node.file)}
            >
              <span className="file-diff-tree-spacer" aria-hidden="true" />
              <FileCode2
                className="file-diff-tree-file"
                size={14}
                strokeWidth={1.7}
                aria-hidden="true"
              />
              <span className="file-diff-tree-name">{node.name}</span>
            </button>
          </li>
        );
      })}
    </>
  );
}

/**
 * Full-diff overlay for one turn's changed files. The comparison text is
 * embedded in the summary, so this works for live events and reloaded
 * history without another host round trip. A left tree lists every file
 * in the set; search filters that tree without another host round trip.
 */
export function FileDiff({
  file,
  files,
  cwd,
  onClose,
}: {
  file: WorkspaceChangedFile;
  files?: readonly WorkspaceChangedFile[];
  cwd?: string;
  onClose: () => void;
}) {
  const { t } = useLocale();
  const set = useMemo(
    () => (files && files.length > 0 ? files : [file]),
    [file, files],
  );
  const [selectedPath, setSelectedPath] = useState(file.display);
  const selected =
    set.find((entry) => entry.display === selectedPath) ?? set[0] ?? file;
  const [query, setQuery] = useState("");
  const extensions = useMemo(() => changeExtensionCounts(set), [set]);
  const allExts = useMemo(() => new Set(extensions.map((row) => row.ext)), [extensions]);
  const [hiddenExts, setHiddenExts] = useState<Set<string>>(() => new Set());
  const enabledExts = useMemo(() => {
    const next = new Set<string>();
    for (const ext of allExts) {
      if (!hiddenExts.has(ext)) next.add(ext);
    }
    return next;
  }, [allExts, hiddenExts]);
  const filteringExts = hiddenExts.size > 0;
  const tree = useMemo(() => changeTree(set), [set]);
  const visible = useMemo(
    () =>
      filterChangeTree(tree, {
        query,
        extensions: filteringExts ? enabledExts : undefined,
      }),
    [enabledExts, filteringExts, query, tree],
  );
  const [openFolders, setOpenFolders] = useState<Set<string>>(
    () => new Set(expandedChangeFolders(tree)),
  );
  const [filterOpen, setFilterOpen] = useState(false);
  const searching = query.trim().length > 0 || filteringExts;
  const shown = searching ? visible : tree;
  const folders = searching ? expandedChangeFolders(visible) : [...openFolders];
  const folderSet = new Set(folders);
  const absolutePath = resolveWorkspacePath(cwd || "", selected.path);
  const { copied, onCopy } = useClipboardCopy(absolutePath);
  const closeRef = useRef<HTMLButtonElement>(null);
  const filterRef = useRef<HTMLInputElement>(null);
  const filterMenuRef = useRef<HTMLDivElement>(null);
  const restoreRef = useRef<HTMLElement | null>(null);
  const onCloseRef = useRef(onClose);
  onCloseRef.current = onClose;
  const closeFilter = useCallback(() => setFilterOpen(false), []);
  const filterOpenRef = useRef(filterOpen);
  filterOpenRef.current = filterOpen;
  useDismiss(filterOpen, filterMenuRef, closeFilter);

  useEffect(() => {
    if (set.some((entry) => entry.display === selectedPath)) return;
    setSelectedPath((set[0] ?? file).display);
  }, [file, selectedPath, set]);

  useEffect(() => {
    if (searching) return;
    setOpenFolders((current) => {
      const next = new Set(current);
      let changed = false;
      for (const path of expandedChangeFolders(tree)) {
        if (next.has(path)) continue;
        next.add(path);
        changed = true;
      }
      return changed ? next : current;
    });
  }, [searching, tree]);

  useEffect(() => {
    restoreRef.current =
      document.activeElement instanceof HTMLElement ? document.activeElement : null;
    closeRef.current?.focus();
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key !== "Escape") return;
      event.stopPropagation();
      if (filterOpenRef.current) {
        setFilterOpen(false);
        return;
      }
      onCloseRef.current();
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
  useDialogChrome(true);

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
        aria-label={selected.display}
      >
        <div className="file-diff-shell">
          <aside className="file-diff-nav" aria-label={t("changes.fileTree")}>
            <div className="file-diff-filter-row">
              <label className="file-diff-filter">
                <Search size={14} strokeWidth={1.8} aria-hidden="true" />
                <input
                  ref={filterRef}
                  type="search"
                  value={query}
                  onChange={(event) => setQuery(event.target.value)}
                  placeholder={t("changes.filterFiles")}
                  aria-label={t("changes.filterFilesAria")}
                  autoComplete="off"
                  spellCheck={false}
                  onKeyDown={(event: ReactKeyboardEvent<HTMLInputElement>) => {
                    if (event.key === "Escape" && query) {
                      event.stopPropagation();
                      setQuery("");
                    }
                  }}
                />
              </label>
              <div className="file-diff-filter-menu-wrap" ref={filterMenuRef}>
                <button
                  type="button"
                  className="file-diff-filter-btn"
                  data-active={filterOpen || filteringExts || undefined}
                  aria-label={t("changes.filterMenu")}
                  title={t("changes.filterMenu")}
                  aria-haspopup="menu"
                  aria-expanded={filterOpen}
                  onClick={() => setFilterOpen((value) => !value)}
                >
                  <ListFilter size={14} strokeWidth={1.8} aria-hidden="true" />
                </button>
                {filterOpen ? (
                  <div
                    className="file-diff-filter-menu"
                    role="menu"
                    aria-label={t("changes.filterMenu")}
                  >
                    <div className="file-diff-filter-menu-head">
                      {t("changes.filterExtensions")}
                    </div>
                    {extensions.map((row) => {
                      const checked = !hiddenExts.has(row.ext);
                      const label =
                        row.ext === CHANGE_NO_EXTENSION
                          ? t("changes.filterNoExtension")
                          : row.ext;
                      return (
                        <button
                          key={row.ext}
                          type="button"
                          role="menuitemcheckbox"
                          aria-checked={checked}
                          className="file-diff-filter-option"
                          onClick={() => {
                            setHiddenExts((current) => {
                              const next = new Set(current);
                              if (next.has(row.ext)) next.delete(row.ext);
                              else next.add(row.ext);
                              return next;
                            });
                          }}
                        >
                          <span
                            className="file-diff-filter-check"
                            data-checked={checked || undefined}
                            aria-hidden="true"
                          >
                            {checked ? (
                              <Check size={12} strokeWidth={2.4} />
                            ) : null}
                          </span>
                          <span className="file-diff-filter-ext">{label}</span>
                          <span className="file-diff-filter-count">{row.count}</span>
                        </button>
                      );
                    })}
                  </div>
                ) : null}
              </div>
            </div>
            {shown.length === 0 ? (
              <div className="file-diff-tree-empty">{t("changes.filterEmpty")}</div>
            ) : (
              <ul className="file-diff-tree-list file-diff-tree-root">
                <ChangeTreeRows
                  nodes={shown}
                  depth={0}
                  selectedPath={selected.display}
                  openFolders={folderSet}
                  onToggleFolder={(path) => {
                    if (searching) return;
                    setOpenFolders((current) => {
                      const next = new Set(current);
                      if (next.has(path)) next.delete(path);
                      else next.add(path);
                      return next;
                    });
                  }}
                  onSelect={(entry) => setSelectedPath(entry.display)}
                />
              </ul>
            )}
          </aside>
          <div className="file-diff-main">
            <header className="attachment-preview-head file-diff-head">
              <span className="attachment-preview-title file-diff-title" title={selected.display}>
                {selected.display}
              </span>
              <span className="file-diff-counts">
                {selected.binary ? (
                  <span className="changed-muted">{t("changes.binary")}</span>
                ) : selected.oversized ? (
                  <span className="changed-muted">{t("changes.oversized")}</span>
                ) : (
                  <>
                    <span className="changed-added">
                      {t("changes.added", { count: formatChangeCount(selected.added) })}
                    </span>
                    <span className="changed-deleted">
                      {t("changes.deleted", { count: formatChangeCount(selected.deleted) })}
                    </span>
                  </>
                )}
              </span>
              {transport.capabilities().revealLocalPath ? (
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
              ) : null}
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
              <FileDiffContent file={selected} split />
            </div>
          </div>
        </div>
      </div>
    </div>,
    dialogPortalTarget(),
  );
}
