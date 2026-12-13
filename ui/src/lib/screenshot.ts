/**
 * Desktop screenshot IPC for the overlay page.
 *
 * The frozen frame is one raw PNG for the whole virtual desktop; the overlay
 * crops and annotates it, then sends the result back as an octet-stream body.
 */
import { invoke } from "@tauri-apps/api/core";
import type { Bounds } from "./screenshot-tools";

export interface ScreenshotMonitor extends Bounds {
  scale: number;
}

/** One frozen frame of the whole virtual desktop, in physical pixels. */
export interface ScreenshotFrame {
  width: number;
  height: number;
  monitors: ScreenshotMonitor[];
}

export async function screenshotFrame(): Promise<ScreenshotFrame | null> {
  try {
    return await invoke<ScreenshotFrame>("screenshot_frame");
  } catch {
    return null;
  }
}

/** The frozen frame as PNG bytes (raw IPC body, delivered as an ArrayBuffer). */
export async function screenshotImage(): Promise<ArrayBuffer> {
  const data = await invoke<ArrayBuffer | Uint8Array | number[]>("screenshot_image");
  const bytes =
    data instanceof ArrayBuffer
      ? new Uint8Array(data)
      : data instanceof Uint8Array
        ? data
        : Uint8Array.from(data);
  return bytes.slice().buffer;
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
