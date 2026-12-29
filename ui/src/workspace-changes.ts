import type {
  WorkspaceChangedFile,
  WorkspaceChangesSummary,
  WorkspaceDiffHunk,
} from "./types";

/** Rows shown before the changed-files list folds. */
export const COLLAPSED_CHANGE_ROWS = 4;

/** Maximum rendered diff lines, matching the DSH preview cap. */
export const MAX_RENDERED_DIFF_LINES = 5000;

const GROUPED = new Intl.NumberFormat("en-US");

/** Total changed-file count (falls back to listed files when total is absent). */
export function changedFileCount(
  changes: Pick<WorkspaceChangesSummary, "total" | "files">,
): number {
  return changes.total > 0 ? changes.total : changes.files.length;
}

/** Totals prefer the summary's full-log numbers, falling back to listed files. */
export function changedLineTotals(
  changes: Pick<WorkspaceChangesSummary, "added" | "deleted" | "files">,
): { added: number; deleted: number } {
  if (typeof changes.added === "number" && typeof changes.deleted === "number") {
    return { added: changes.added, deleted: changes.deleted };
  }
  return changes.files.reduce(
    (sum, file) => ({
      added: sum.added + (file.added || 0),
      deleted: sum.deleted + (file.deleted || 0),
    }),
    { added: 0, deleted: 0 },
  );
}

/** Format a line count with thousands separators. */
export function formatChangeCount(count: number): string {
  return GROUPED.format(Number.isFinite(count) ? count : 0);
}

/** Rows visible in the card: fold past four files unless expanded. */
export function visibleChangedFiles(
  files: readonly WorkspaceChangedFile[],
  expanded: boolean,
): readonly WorkspaceChangedFile[] {
  return !expanded && files.length > COLLAPSED_CHANGE_ROWS
    ? files.slice(0, COLLAPSED_CHANGE_ROWS)
    : files;
}

/** Resolve a summary-relative path against the turn's working directory. */
export function resolveWorkspacePath(cwd: string, path: string): string {
  if (!path) return cwd || "";
  if (/^(?:[A-Za-z]:[\\/]|\\\\|\/)/.test(path)) return path;
  const base = (cwd || "").replace(/[\\/]+$/u, "");
  const relative = path.replace(/^\.\//u, "");
  if (!base) return relative;
  const separator = base.includes("\\") && !base.includes("/") ? "\\" : "/";
  return `${base}${separator}${separator === "\\" ? relative.replace(/\//gu, "\\") : relative}`;
}

export interface UnifiedDiffRow {
  kind: "add" | "del" | "context";
  oldNo?: number;
  newNo?: number;
  text: string;
}

/** Number a unified hunk's lines on both sides. */
export function hunkRows(hunk: WorkspaceDiffHunk): UnifiedDiffRow[] {
  let oldNo = hunk.oldStart;
  let newNo = hunk.newStart;
  return (hunk.lines || []).map((line) => {
    const prefix = line[0];
    const text = line.slice(1);
    if (prefix === "+") {
      return { kind: "add", newNo: newNo++, text };
    }
    if (prefix === "-") {
      return { kind: "del", oldNo: oldNo++, text };
    }
    return { kind: "context", oldNo: oldNo++, newNo: newNo++, text };
  });
}

/** One side-by-side row: the old side, the new side, or both. */
export interface SplitRow {
  left?: { no: number; text: string; kind: "del" | "context" };
  right?: { no: number; text: string; kind: "add" | "context" };
}

/**
 * Pair a hunk's lines for the side-by-side view: each run of deletions is
 * aligned with the following run of additions row by row, and context lines
 * sit on both sides. A shorter side leaves an empty cell.
 */
export function splitRows(hunk: WorkspaceDiffHunk): SplitRow[] {
  const rows: SplitRow[] = [];
  let dels: Array<NonNullable<SplitRow["left"]>> = [];
  let adds: Array<NonNullable<SplitRow["right"]>> = [];
  const flush = () => {
    for (let index = 0; index < Math.max(dels.length, adds.length); index += 1) {
      const left = dels[index];
      const right = adds[index];
      rows.push({
        ...(left === undefined ? {} : { left }),
        ...(right === undefined ? {} : { right }),
      });
    }
    dels = [];
    adds = [];
  };
  for (const row of hunkRows(hunk)) {
    if (row.kind === "del") {
      dels.push({ no: row.oldNo as number, text: row.text, kind: "del" });
    } else if (row.kind === "add") {
      adds.push({ no: row.newNo as number, text: row.text, kind: "add" });
    } else {
      flush();
      rows.push({
        left: { no: row.oldNo as number, text: row.text, kind: "context" },
        right: { no: row.newNo as number, text: row.text, kind: "context" },
      });
    }
  }
  flush();
  return rows;
}

/** Cap rendered rows across all hunks, returning how many lines were dropped. */
export function cappedDiffRows(hunks: readonly WorkspaceDiffHunk[]): {
  hunks: Array<{ hunk: WorkspaceDiffHunk; rows: UnifiedDiffRow[] }>;
  truncated: boolean;
} {
  let budget = MAX_RENDERED_DIFF_LINES;
  let truncated = false;
  const kept: Array<{ hunk: WorkspaceDiffHunk; rows: UnifiedDiffRow[] }> = [];
  for (const hunk of hunks) {
    if (budget <= 0) {
      truncated = true;
      break;
    }
    const rows = hunkRows(hunk);
    if (rows.length > budget) {
      kept.push({ hunk, rows: rows.slice(0, budget) });
      budget = 0;
      truncated = true;
    } else {
      kept.push({ hunk, rows });
      budget -= rows.length;
    }
  }
  return { hunks: kept, truncated };
}

/** One file in the compare-dialog tree, with its original index. */
export interface ChangeTreeFile {
  kind: "file";
  name: string;
  path: string;
  file: WorkspaceChangedFile;
}

/** One folder in the compare-dialog tree. Nested dirs keep a slash-joined path. */
export interface ChangeTreeFolder {
  kind: "folder";
  name: string;
  path: string;
  children: ChangeTreeNode[];
}

export type ChangeTreeNode = ChangeTreeFolder | ChangeTreeFile;

function compareTreeNames(left: string, right: string): number {
  return left.localeCompare(right, undefined, { numeric: true, sensitivity: "base" });
}

function folderChild(parent: ChangeTreeFolder, name: string): ChangeTreeFolder {
  const existing = parent.children.find(
    (child): child is ChangeTreeFolder => child.kind === "folder" && child.name === name,
  );
  if (existing) return existing;
  const folder: ChangeTreeFolder = {
    kind: "folder",
    name,
    path: parent.path ? `${parent.path}/${name}` : name,
    children: [],
  };
  parent.children.push(folder);
  return folder;
}

/** Nested folders and files from slash-separated display paths. */
export function changeTree(files: readonly WorkspaceChangedFile[]): ChangeTreeNode[] {
  const root: ChangeTreeFolder = { kind: "folder", name: "", path: "", children: [] };
  for (const file of files) {
    const parts = file.display.split("/").filter(Boolean);
    if (parts.length === 0) continue;
    let folder = root;
    for (const name of parts.slice(0, -1)) {
      folder = folderChild(folder, name);
    }
    folder.children.push({
      kind: "file",
      name: parts[parts.length - 1] as string,
      path: file.display,
      file,
    });
  }
  const sortNode = (node: ChangeTreeNode) => {
    if (node.kind !== "folder") return;
    node.children.sort((left, right) => {
      if (left.kind !== right.kind) return left.kind === "folder" ? -1 : 1;
      return compareTreeNames(left.name, right.name);
    });
    node.children.forEach(sortNode);
  };
  sortNode(root);
  return root.children;
}

/** Extension key used by the compare-dialog filter; files without a suffix are `(none)`. */
export const CHANGE_NO_EXTENSION = "(none)";

/** Lowercase `.ext` from a display path, or `(none)` when there is no suffix. */
export function changeFileExtension(path: string): string {
  const name = path.split("/").pop() ?? path;
  const dot = name.lastIndexOf(".");
  if (dot <= 0 || dot === name.length - 1) return CHANGE_NO_EXTENSION;
  return `.${name.slice(dot + 1).toLowerCase()}`;
}

/** Count files per extension, sorted by count then name. */
export function changeExtensionCounts(
  files: readonly WorkspaceChangedFile[],
): Array<{ ext: string; count: number }> {
  const counts = new Map<string, number>();
  for (const file of files) {
    const ext = changeFileExtension(file.display);
    counts.set(ext, (counts.get(ext) ?? 0) + 1);
  }
  return [...counts.entries()]
    .map(([ext, count]) => ({ ext, count }))
    .sort((left, right) => right.count - left.count || compareTreeNames(left.ext, right.ext));
}

export interface ChangeTreeFilter {
  query?: string;
  /** When set, only these extensions stay visible. An empty set hides every file. */
  extensions?: ReadonlySet<string>;
}

/** Keep folders that still have a matching file after search and extension filters. */
export function filterChangeTree(
  nodes: readonly ChangeTreeNode[],
  queryOrFilter: string | ChangeTreeFilter,
): ChangeTreeNode[] {
  const filter: ChangeTreeFilter =
    typeof queryOrFilter === "string" ? { query: queryOrFilter } : queryOrFilter;
  const needle = (filter.query ?? "").trim().toLowerCase();
  const extensions = filter.extensions;
  const visit = (node: ChangeTreeNode): ChangeTreeNode | null => {
    if (node.kind === "file") {
      if (needle && !node.path.toLowerCase().includes(needle)) return null;
      if (extensions && !extensions.has(changeFileExtension(node.path))) return null;
      return node;
    }
    const children = node.children
      .map(visit)
      .filter((child): child is ChangeTreeNode => child !== null);
    if (children.length === 0) return null;
    return { ...node, children };
  };
  return nodes
    .map(visit)
    .filter((node): node is ChangeTreeNode => node !== null);
}

/** Folder paths that should start expanded so every remaining file is visible. */
export function expandedChangeFolders(nodes: readonly ChangeTreeNode[]): string[] {
  const open: string[] = [];
  const walk = (node: ChangeTreeNode) => {
    if (node.kind !== "folder") return;
    open.push(node.path);
    node.children.forEach(walk);
  };
  nodes.forEach(walk);
  return open;
}
