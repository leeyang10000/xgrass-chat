import type { HistoryTool, PresentedFile } from "./types";
import { IMAGE_EXTENSIONS } from "./preview.ts";

/**
 * Keep declaration order, but a later declaration of the same path replaces
 * the earlier one so a corrected description wins.
 */
export function mergePresentedFiles(
  current: PresentedFile[],
  incoming: PresentedFile[],
): PresentedFile[] {
  if (incoming.length === 0) return current;
  const next = [...current];
  let changed = false;
  for (const file of incoming) {
    const index = next.findIndex((value) => value.path === file.path);
    if (index === -1) {
      next.push(file);
      changed = true;
      continue;
    }
    const description = file.description ?? next[index].description;
    const taskId = file.taskId ?? next[index].taskId;
    if (
      next[index].description === description &&
      next[index].path === file.path &&
      next[index].taskId === taskId
    ) {
      continue;
    }
    next[index] = {
      path: file.path,
      ...(description !== undefined ? { description } : {}),
      ...(taskId != null ? { taskId } : {}),
    };
    changed = true;
  }
  return changed ? next : current;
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
  return files;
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
