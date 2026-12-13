/**
 * Desktop screenshot IPC for the overlay page.
 *
 * The frozen frame is the monitor under the cursor. Rust wraps it as a BMP and
 * serves it through the `screenshot://` protocol, so the webview fetches and
 * decodes it itself instead of receiving a 33MB IPC buffer. The overlay crops
 * and annotates it, then sends the result back as an octet-stream body.
 */
import { invoke } from "@tauri-apps/api/core";
import type { Bounds } from "./screenshot-tools";

export interface ScreenshotMonitor extends Bounds {
  scale: number;
}

/** A window/control rectangle with its EnumWindows Z order (0 = frontmost). */
export interface ScreenshotWindow extends Bounds {
  z: number;
}

/** One frozen monitor, in physical pixels relative to its own top-left. */
export interface ScreenshotFrame {
  width: number;
  height: number;
  monitors: ScreenshotMonitor[];
  /** Visible windows and child controls, for hover-to-select. */
  windows: ScreenshotWindow[];
  /** Cursor on this monitor, so the first frame can highlight a window. */
  cursorX: number;
  cursorY: number;
  /** Custom-protocol URL serving the frozen BMP. */
  url: string;
}

export async function screenshotFrame(): Promise<ScreenshotFrame | null> {
  try {
    return await invoke<ScreenshotFrame>("screenshot_frame");
  } catch {
    return null;
  }
}

/** Fetch and decode the frozen frame; the protocol response is a BMP. */
export async function screenshotBitmap(url: string): Promise<ImageBitmap> {
  const response = await fetch(url, { cache: "no-store" });
  if (!response.ok) throw new Error(`截图加载失败（${response.status}）`);
  const blob = await response.blob();
  return createImageBitmap(blob);
}

/** Tell Rust the frozen frame is painted so it can reveal the overlay. */
export async function screenshotShown(paintedMillis: number): Promise<void> {
  await invoke("screenshot_shown", { paintedMs: paintedMillis });
}

const RAW_BODY = { headers: { "Content-Type": "application/octet-stream" } };

/** Copy the annotated crop to the clipboard, attach it to the composer, close. */
export async function finishScreenshot(png: Uint8Array): Promise<void> {
  await invoke("finish_screenshot", png, RAW_BODY);
}

/** Ask for a path with the system dialog and write the PNG there. */
export async function saveScreenshot(png: Uint8Array): Promise<void> {
  await invoke("save_screenshot", png, RAW_BODY);
}

export async function cancelScreenshot(): Promise<void> {
  await invoke("cancel_screenshot");
}
