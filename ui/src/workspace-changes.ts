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
