/**
 * Desktop screenshot IPC for the overlay page.
 *
 * The frozen frame is the monitor under the cursor, delivered as raw RGBA so
 * the overlay can paint it with `putImageData` and no decode step. The overlay
 * crops and annotates it, then sends the result back as an octet-stream body.
 */
import { invoke } from "@tauri-apps/api/core";
import type { Bounds } from "./screenshot-tools";

export interface ScreenshotMonitor extends Bounds {
  scale: number;
}

/** One frozen monitor, in physical pixels relative to its own top-left. */
export interface ScreenshotFrame {
  width: number;
  height: number;
  monitors: ScreenshotMonitor[];
  /** Visible windows and child controls, for hover-to-select. */
  windows: Bounds[];
  /** Cursor on this monitor, so the first frame can highlight a window. */
  cursorX: number;
  cursorY: number;
}

export async function screenshotFrame(): Promise<ScreenshotFrame | null> {
  try {
    return await invoke<ScreenshotFrame>("screenshot_frame");
  } catch {
    return null;
  }
}

/** The frozen frame's raw RGBA pixels (row-major, four bytes per pixel). */
export async function screenshotImage(): Promise<Uint8ClampedArray> {
  const data = await invoke<ArrayBuffer | Uint8Array | number[]>("screenshot_image");
  if (data instanceof ArrayBuffer) return new Uint8ClampedArray(data);
  if (data instanceof Uint8Array) {
    return new Uint8ClampedArray(data.buffer, data.byteOffset, data.byteLength);
  }
  return Uint8ClampedArray.from(data);
}

/** Tell Rust the frozen frame is painted so it can reveal the overlay. */
export async function screenshotShown(): Promise<void> {
  await invoke("screenshot_shown");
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
