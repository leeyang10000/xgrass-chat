import type { HistoryTool, PresentedFile } from "./types";
import { IMAGE_EXTENSIONS } from "./preview.ts";

/**
 * Slash-unify a presented path so relative `present` args and canonical
 * tool results can be compared. Windows prefixes and `./` segments drop out.
 */
export function presentedPathKey(path: string): string {
  let value = path.trim().replace(/\\/g, "/");
  if (value.startsWith("//?/") || value.startsWith("//./")) {
    value = value.slice(4);
  }
  if (/^[a-zA-Z]:/.test(value)) {
    value = value[0].toUpperCase() + value.slice(1);
  }
  const drive = /^[A-Z]:/.test(value);
  const unc = value.startsWith("//");
  const absolute = value.startsWith("/");
  const parts: string[] = [];
  for (const part of value.split("/")) {
    if (!part || part === ".") continue;
    if (part === ".." && parts.length > 0 && parts[parts.length - 1] !== "..") {
      parts.pop();
      continue;
    }
    parts.push(part);
  }
  let out = parts.join("/");
  if (unc) out = `//${out.replace(/^\/+/, "")}`;
  else if (!drive && absolute) out = `/${out}`;
  return out;
}

function looksWindowsPath(path: string): boolean {
  return /^[A-Z]:/i.test(path);
}

/** True when two declarations name the same file, even if one path is relative. */
export function presentedPathsMatch(a: string, b: string): boolean {
  const left = presentedPathKey(a);
  const right = presentedPathKey(b);
  if (!left || !right) return false;
  if (left === right) return true;
  const windows = looksWindowsPath(left) || looksWindowsPath(right);
  if (windows && left.toLowerCase() === right.toLowerCase()) return true;
  const [longer, shorter] =
    left.length >= right.length ? [left, right] : [right, left];
  const suffix = shorter.startsWith("/") ? shorter : `/${shorter}`;
  if (windows) {
    return longer.toLowerCase().endsWith(suffix.toLowerCase());
  }
  return longer.endsWith(suffix);
}

function isAbsolutePresentedPath(path: string): boolean {
  const key = presentedPathKey(path);
  return key.startsWith("/") || looksWindowsPath(key);
}

/** Prefer a canonical absolute path over a relative declaration of the same file. */
export function preferPresentedPath(current: string, incoming: string): string {
  const currentAbs = isAbsolutePresentedPath(current);
  const incomingAbs = isAbsolutePresentedPath(incoming);
  if (currentAbs !== incomingAbs) return currentAbs ? current : incoming;
  return presentedPathKey(incoming).length > presentedPathKey(current).length
    ? incoming
    : current;
}

function samePresentedFile(a: PresentedFile, b: PresentedFile): boolean {
  return (
    a.path === b.path && a.description === b.description && a.taskId === b.taskId
  );
}

function samePresentedFileReference(a: PresentedFile, b: PresentedFile): boolean {
  if (a.taskId != null && b.taskId != null && a.taskId !== b.taskId) {
    return false;
  }
  if (presentedPathsMatch(a.path, b.path)) return true;
  if (
    a.taskId == null ||
    b.taskId == null ||
    a.taskId <= 0 ||
    a.taskId !== b.taskId
  ) {
    return false;
  }
  const left = fileBasename(a.path);
  const right = fileBasename(b.path);
  if (!left || !right) return false;
  const windows =
    looksWindowsPath(presentedPathKey(a.path)) ||
    looksWindowsPath(presentedPathKey(b.path));
  return windows
    ? left.toLowerCase() === right.toLowerCase()
    : left === right;
}

/** Collapse equivalent paths; later description and task id win. */
function compactPresentedFiles(files: PresentedFile[]): PresentedFile[] {
  const next: PresentedFile[] = [];
  for (const file of files) {
    const index = next.findIndex((value) =>
      samePresentedFileReference(value, file),
    );
    if (index === -1) {
      next.push(file);
      continue;
    }
    const path = preferPresentedPath(next[index].path, file.path);
    const description = file.description ?? next[index].description;
    const taskId = file.taskId ?? next[index].taskId;
    if (
      next[index].path === path &&
      next[index].description === description &&
      next[index].taskId === taskId
    ) {
      continue;
    }
    next[index] = {
      path,
      ...(description !== undefined ? { description } : {}),
      ...(taskId != null ? { taskId } : {}),
    };
  }
  return next;
}

/**
 * Keep declaration order, but a later declaration of the same file replaces
 * the earlier one so a corrected description wins. Relative and absolute
 * spellings of one path collapse to a single card.
 */
export function mergePresentedFiles(
  current: PresentedFile[],
  incoming: PresentedFile[],
): PresentedFile[] {
  if (incoming.length === 0 && current.length <= 1) return current;
  const next = compactPresentedFiles(
    incoming.length === 0 ? current : current.concat(incoming),
  );
  if (
    next.length === current.length &&
    next.every((file, index) => samePresentedFile(file, current[index] ?? file))
  ) {
    return current;
  }
  return next;
}

/** Validate a `files` array from a `present` result. */
export function presentedFilesFrom(value: unknown): PresentedFile[] {
  if (!Array.isArray(value)) return [];
  const files: PresentedFile[] = [];
  for (const raw of value) {
    if (!raw || typeof raw !== "object") continue;
    const record = raw as Record<string, unknown>;
    if (typeof record.path !== "string") continue;
    const path = record.path.trim();
    if (!path) continue;
    const description =
      typeof record.description === "string" && record.description.trim()
        ? record.description.trim()
        : undefined;
    const taskId =
      typeof record.taskId === "number" && Number.isFinite(record.taskId)
        ? record.taskId
        : undefined;
    files.push({
      path,
      ...(description ? { description } : {}),
      ...(taskId != null && taskId > 0 ? { taskId } : {}),
    });
  }
  return compactPresentedFiles(files);
}

/** Attach a source task id to files that do not already have one. */
export function stampPresentedTaskId(
  files: PresentedFile[],
  taskId: number,
): PresentedFile[] {
  if (!Number.isFinite(taskId) || taskId <= 0 || files.length === 0) return files;
  let changed = false;
  const next = files.map((file) => {
    if (file.taskId != null) return file;
    changed = true;
    return { ...file, taskId };
  });
  return changed ? next : files;
}

/** Files carried by live `tool-end` metadata or stored `tool/result.meta`. */
export function presentedFromDetails(
  details: Record<string, unknown> | null | undefined,
): PresentedFile[] {
  return presentedFilesFrom(details?.files);
}

/** Rebuild a turn's deliveries from stored tool records. */
export function presentedFromTool(tool: HistoryTool): PresentedFile[] {
  if (tool.name !== "present") return [];
  return presentedFromDetails(
    (tool.details as Record<string, unknown> | null | undefined) || null,
  );
}

/** Trailing path segment for a slash- or backslash-separated path. */
export function fileBasename(path: string): string {
  const at = Math.max(path.lastIndexOf("/"), path.lastIndexOf("\\"));
  return at === -1 ? path : path.slice(at + 1);
}

/** Trailing extension in lower case, or an empty string. */
export function fileExtension(path: string): string {
  const name = fileBasename(path);
  const index = name.lastIndexOf(".");
  if (index <= 0 || index === name.length - 1) return "";
  return name.slice(index + 1).toLowerCase();
}

const TYPE_LABELS: Record<string, string> = {
  md: "Markdown",
  markdown: "Markdown",
  mdx: "Markdown",
  txt: "Text",
  text: "Text",
  py: "Python",
  rs: "Rust",
  js: "JavaScript",
  mjs: "JavaScript",
  cjs: "JavaScript",
  jsx: "React",
  ts: "TypeScript",
  tsx: "TypeScript",
  json: "JSON",
  jsonc: "JSON",
  yaml: "YAML",
  yml: "YAML",
  toml: "TOML",
  xml: "XML",
  html: "HTML",
  htm: "HTML",
  css: "CSS",
  scss: "CSS",
  less: "CSS",
  csv: "CSV",
  tsv: "TSV",
  pdf: "PDF",
  docx: "Word",
  doc: "Word",
  xlsx: "Excel",
  xls: "Excel",
  pptx: "PowerPoint",
  ppt: "PowerPoint",
  mp3: "Audio",
  wav: "Audio",
  ogg: "Audio",
  m4a: "Audio",
  flac: "Audio",
  mp4: "Video",
  webm: "Video",
  mov: "Video",
  mkv: "Video",
  sh: "Shell",
  bash: "Shell",
  zsh: "Shell",
  ps1: "PowerShell",
  bat: "Batch",
  go: "Go",
  java: "Java",
  c: "C",
  h: "C",
  cc: "C++",
  cpp: "C++",
  hpp: "C++",
  cs: "C#",
  rb: "Ruby",
  php: "PHP",
  swift: "Swift",
  kt: "Kotlin",
  sql: "SQL",
  ipynb: "Notebook",
};

for (const extension of IMAGE_EXTENSIONS) TYPE_LABELS[extension] = "Image";

/** Friendly type name for the card's second line. */
export function presentedTypeLabel(path: string, fallback: string): string {
  const extension = fileExtension(path);
  if (!extension) return fallback;
  return TYPE_LABELS[extension] ?? extension.toUpperCase();
}
