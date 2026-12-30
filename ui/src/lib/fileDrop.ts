/** Geometry for composer file-drop overlay and accept targeting. */

export const APP_PANE_SELECTOR = ".app-pane-wrap";
export const CHAT_PANE_SELECTOR = ".chat-pane";
export const TASK_PREVIEW_SELECTOR = ".task-preview-card";

export type FileDropScope = "chat" | "task";

export type FileDropRects = {
  chat: { left: number; right: number; top: number; bottom: number } | null;
  app: { left: number; right: number; top: number; bottom: number } | null;
  task: { left: number; right: number; top: number; bottom: number } | null;
};

export function pointInRect(
  rect: FileDropRects[keyof FileDropRects],
  x: number,
  y: number,
): boolean {
  if (!rect) return false;
  return x >= rect.left && x <= rect.right && y >= rect.top && y <= rect.bottom;
}

/** Tauri drag-drop positions are physical pixels; DOM rects are CSS pixels. */
export function cssPointFromPhysical(
  position: { x: number; y: number },
  scale: number,
): { x: number; y: number } {
  const factor = scale > 0 ? scale : 1;
  return { x: position.x / factor, y: position.y / factor };
}

export function liveDropRect(selector: string): DOMRect | null {
  const node = document.querySelector(selector);
  if (!(node instanceof Element)) return null;
  const rect = node.getBoundingClientRect();
  if (rect.width <= 0 || rect.height <= 0) return null;
  return rect;
}

export function liveDropRects(): FileDropRects {
  return {
    chat: liveDropRect(CHAT_PANE_SELECTOR),
    app: liveDropRect(APP_PANE_SELECTOR),
    task: liveDropRect(TASK_PREVIEW_SELECTOR),
  };
}

/** Overlay is scoped to the chat column, or the task popup when that composer is active. */
export function fileDropShowsOverlay(
  scope: FileDropScope,
  x: number,
  y: number,
  rects: FileDropRects,
): boolean {
  if (scope === "task") return pointInRect(rects.task, x, y);
  if (rects.task) return false;
  if (pointInRect(rects.app, x, y)) return false;
  return pointInRect(rects.chat, x, y);
}

/** Chat still accepts drops on the task-list rail; the app pane and task popup do not. */
export function fileDropAccepts(
  scope: FileDropScope,
  x: number,
  y: number,
  rects: FileDropRects,
): boolean {
  if (scope === "task") return pointInRect(rects.task, x, y);
  if (rects.task) return false;
  return !pointInRect(rects.app, x, y);
}

/**
 * WebView2's HTML5 FileList is empty or 0-byte for many OS drops (video).
 * On Tauri the native `onDragDropEvent` paths are the source of truth.
 */
export function html5DropAttachesFiles(isTauri: boolean): boolean {
  return !isTauri;
}

/** Desktop native drop (`chat_read_file`) reads the whole file into the webview. */
export const TAURI_DROP_MAX_BYTES = 50 * 1024 * 1024;
export const TAURI_DROP_MAX_LABEL = "50 MB";

export function droppedFileName(path: string): string {
  const parts = path.replace(/\\/g, "/").split("/");
  const name = parts[parts.length - 1] ?? "";
  return name.trim() || path;
}

export function droppedFileErrorKind(
  error: unknown,
): "too_large" | "not_file" | "empty" | "read_failed" {
  const message = error instanceof Error ? error.message : String(error ?? "");
  const lower = message.toLowerCase();
  if (lower.includes("larger than")) return "too_large";
  if (lower.includes("not a file")) return "not_file";
  if (lower.includes("empty")) return "empty";
  return "read_failed";
}

export function droppedFileErrorKey(
  kind: ReturnType<typeof droppedFileErrorKind>,
): | "composer.dropTooLarge"
  | "composer.dropNotFile"
  | "composer.dropEmptyFile"
  | "composer.dropReadFailed" {
  if (kind === "too_large") return "composer.dropTooLarge";
  if (kind === "not_file") return "composer.dropNotFile";
  if (kind === "empty") return "composer.dropEmptyFile";
  return "composer.dropReadFailed";
}
