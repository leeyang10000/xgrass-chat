/** Pure previews for file-edit tools: Codex-style unified diffs and patch counts. */
import type { WorkspaceDiffHunk } from "./types";
import { fileBasename } from "./present.ts";

export interface PatchLine {
  prefix: " " | "+" | "-";
  text: string;
}

export interface PatchHunk {
  lines: PatchLine[];
  endOfFile: boolean;
}

export type PatchOperation =
  | { kind: "add"; path: string; lines: string[] }
  | { kind: "delete"; path: string }
  | {
      kind: "update";
      path: string;
      moveTo?: string;
      hunks: PatchHunk[];
    };

export interface TextEditPreview {
  hunks: WorkspaceDiffHunk[];
  added: number;
  deleted: number;
  firstChange: string;
}

export interface FilePatchPreview extends TextEditPreview {
  path: string;
  moveTo?: string;
  kind: "add" | "delete" | "update";
}

export interface PatchPreview {
  operations: PatchOperation[];
  files: FilePatchPreview[];
  added: number;
  deleted: number;
  error: string;
}

/** Mimic Rust's `str::lines()`: normalize CRLF and omit one trailing newline's empty item. */
function rustLines(input: string): string[] {
  const lines = input.replace(/\r\n?/g, "\n").split("\n");
  if (lines.length > 0 && lines[lines.length - 1] === "") lines.pop();
  return lines;
}

function textLines(text: string): string[] {
  const lines = text.replace(/\r\n?/g, "\n").split("\n");
  if (lines.length > 0 && lines[lines.length - 1] === "") lines.pop();
  return lines;
}

/**
 * Parse `*** Begin Patch` input exactly like the backend's `parse_patch`
 * (crates/xgrass-harness/src/tools/fs.rs): add/delete/update operations with
 * per-file hunks and `*** Move to:` / `*** End of File` directives.
 */
export function parseApplyPatch(input: string): PatchOperation[] {
  const lines = rustLines(input);
  if (lines[0]?.trim() !== "*** Begin Patch") {
    throw new Error("patch must start with *** Begin Patch");
  }
  if (lines[lines.length - 1]?.trim() !== "*** End Patch") {
    throw new Error("patch must end with *** End Patch");
  }
  const operations: PatchOperation[] = [];
  let index = 1;
  while (index < lines.length - 1) {
    const line = lines[index];
    if (line.startsWith("*** Add File: ")) {
      const path = line.slice("*** Add File: ".length);
      index += 1;
      const content: string[] = [];
      while (index < lines.length - 1 && !lines[index].startsWith("*** ")) {
        const entry = lines[index];
        content.push(entry.startsWith("+") ? entry.slice(1) : entry);
        index += 1;
      }
      operations.push({ kind: "add", path, lines: content });
    } else if (line.startsWith("*** Delete File: ")) {
      operations.push({
        kind: "delete",
        path: line.slice("*** Delete File: ".length),
      });
      index += 1;
    } else if (line.startsWith("*** Update File: ")) {
      const path = line.slice("*** Update File: ".length);
      index += 1;
      let moveTo: string | undefined;
      if (index < lines.length - 1) {
        if (lines[index].startsWith("*** Move to: ")) {
          moveTo = lines[index].slice("*** Move to: ".length);
          index += 1;
        }
      }
      const hunks: PatchHunk[] = [];
      let current: PatchHunk | null = null;
      while (index < lines.length - 1) {
        const entry = lines[index];
        if (entry.startsWith("*** ") && !entry.startsWith("*** End of File")) {
          break;
        }
        if (entry.startsWith("@@")) {
          if (current) hunks.push(current);
          current = { lines: [], endOfFile: false };
        } else if (entry === "*** End of File") {
          if (current) current.endOfFile = true;
        } else {
          if (!current) throw new Error("patch hunk line before its @@ header");
          const prefix = entry.length > 0 ? entry[0] : " ";
          const rest = entry.slice(1);
          if (prefix === " " || prefix === "+" || prefix === "-") {
            current.lines.push({ prefix, text: rest });
          } else {
            current.lines.push({ prefix: " ", text: entry });
          }
        }
        index += 1;
      }
      if (current) hunks.push(current);
      if (hunks.length === 0) {
        throw new Error(`update for ${path} has no hunks`);
      }
      operations.push({
        kind: "update",
        path,
        ...(moveTo === undefined ? {} : { moveTo }),
        hunks,
      });
    } else if (line.trim() === "") {
      index += 1;
    } else {
      throw new Error(`unrecognized patch line: ${line}`);
    }
  }
  return operations;
}

function firstNonEmpty(lines: readonly string[]): string {
  return lines.find((line) => line.trim() !== "") ?? "";
}

/** Full new file content as an add-only unified diff numbered from line 1. */
export function writeFilePreview(content: string): TextEditPreview {
  const lines = textLines(content);
  return {
    hunks:
      lines.length > 0
        ? [
            {
              oldStart: 0,
              oldLines: 0,
              newStart: 1,
              newLines: lines.length,
              lines: lines.map((line) => `+${line}`),
            },
          ]
        : [],
    added: lines.length,
    deleted: 0,
    firstChange: firstNonEmpty(lines),
  };
}

/** Unified diff for one literal `edit` replacement (old lines then new lines). */
export function editFilePreview(
  oldText: string,
  newText: string,
): TextEditPreview {
  const oldLines = textLines(oldText);
  const newLines = textLines(newText);
  const lines = [
    ...oldLines.map((line) => `-${line}`),
    ...newLines.map((line) => `+${line}`),
  ];
  return {
    hunks:
      lines.length > 0
        ? [
            {
              oldStart: 1,
              oldLines: oldLines.length,
              newStart: 1,
              newLines: newLines.length,
              lines,
            },
          ]
        : [],
    added: newLines.length,
    deleted: oldLines.length,
    firstChange: firstNonEmpty(newLines) || firstNonEmpty(oldLines),
  };
}

function previewOperation(operation: PatchOperation): FilePatchPreview {
  if (operation.kind === "add") {
    const lines = operation.lines;
    return {
      path: operation.path,
      kind: "add",
      hunks:
        lines.length > 0
          ? [
              {
                oldStart: 0,
                oldLines: 0,
                newStart: 1,
                newLines: lines.length,
                lines: lines.map((line) => `+${line}`),
              },
            ]
          : [],
      added: lines.length,
      deleted: 0,
      firstChange: firstNonEmpty(lines),
    };
  }
  if (operation.kind === "delete") {
    return {
      path: operation.path,
      kind: "delete",
      hunks: [],
      added: 0,
      deleted: 0,
      firstChange: "",
    };
  }
  let oldNo = 1;
  let newNo = 1;
  let added = 0;
  let deleted = 0;
  let firstAdded = "";
  let firstDeleted = "";
  const hunks: WorkspaceDiffHunk[] = [];
  for (const hunk of operation.hunks) {
    const oldStart = oldNo;
    const newStart = newNo;
    let oldCount = 0;
    let newCount = 0;
    const lines: string[] = [];
    for (const line of hunk.lines) {
      lines.push(`${line.prefix}${line.text}`);
      if (line.prefix === " ") {
        oldCount += 1;
        newCount += 1;
        oldNo += 1;
        newNo += 1;
      } else if (line.prefix === "-") {
        oldCount += 1;
        oldNo += 1;
        deleted += 1;
        if (!firstDeleted && line.text.trim() !== "") firstDeleted = line.text;
      } else {
        newCount += 1;
        newNo += 1;
        added += 1;
        if (!firstAdded && line.text.trim() !== "") firstAdded = line.text;
      }
    }
    hunks.push({
      oldStart,
      oldLines: oldCount,
      newStart,
      newLines: newCount,
      lines,
    });
  }
  return {
    path: operation.path,
    ...(operation.moveTo === undefined ? {} : { moveTo: operation.moveTo }),
    kind: "update",
    hunks,
    added,
    deleted,
    firstChange: firstAdded || firstDeleted,
  };
}

/** Parse and summarize one `apply_patch` input; malformed patches report an error text. */
export function previewPatch(input: string): PatchPreview {
  let operations: PatchOperation[];
  try {
    operations = parseApplyPatch(input);
  } catch (error) {
    return {
      operations: [],
      files: [],
      added: 0,
      deleted: 0,
      error: error instanceof Error ? error.message : String(error),
    };
  }
  const files = operations.map(previewOperation);
  return {
    operations,
    files,
    added: files.reduce((sum, file) => sum + file.added, 0),
    deleted: files.reduce((sum, file) => sum + file.deleted, 0),
    error: "",
  };
}

/** Short display name for an operation's resulting file. */
export function patchFileName(file: Pick<FilePatchPreview, "path" | "moveTo">): string {
  return fileBasename(file.moveTo ?? file.path);
}
