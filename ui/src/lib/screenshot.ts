/**
 * Desktop screenshot IPC for the overlay page.
 *
 * The frozen frame is the monitor under the cursor. Rust wraps it as a BMP and
 * serves it through the `screenshot://` protocol. On Windows Rust also blits
 * the frame onto the overlay window before revealing it and keeps the page
 * transparent above it, so the 4K BMP is only fetched when a mosaic stroke
 * needs pixels. Confirming or saving sends the crop rectangle plus the
 * annotation layer's raw RGBA; Rust crops the BMP it already holds and returns
 * the encoded PNG as binary IPC, so no base64 and no second decode.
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

const RAW_BODY = { headers: { "Content-Type": "application/octet-stream" } };

/**
 * Copy the cropped frame to the clipboard, attach it to the composer, close.
 * `request` is a crop header plus an optional RGBA layer, from
 * `encodeCropRequest`.
 */
export async function finishScreenshot(request: Uint8Array): Promise<void> {
  await invoke("finish_screenshot", request, RAW_BODY);
}

/** Ask for a path with the system dialog and write the PNG there. */
export async function saveScreenshot(request: Uint8Array): Promise<void> {
  await invoke("save_screenshot", request, RAW_BODY);
}

/**
 * Collect the PNG Rust encoded for a `screenshot-captured` event. Binary IPC,
 * so the main window receives the bytes without base64.
 */
export async function takeScreenshotCrop(id: string): Promise<Uint8Array> {
  const data = await invoke<ArrayBuffer | number[]>("take_screenshot_crop", {
    id,
  });
  return data instanceof ArrayBuffer
    ? new Uint8Array(data)
    : new Uint8Array(data);
}

export async function cancelScreenshot(): Promise<void> {
  await invoke("cancel_screenshot");
}
