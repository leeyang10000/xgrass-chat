import type { CSSProperties } from "react";
import type { CuaPreviewPointer } from "../desktopBridge";

export type PreviewPointerCue = CuaPreviewPointer;

export function pointerSourceSize(
  cue: Pick<CuaPreviewPointer, "sourceWidth" | "sourceHeight">,
  fallbackWidth: number,
  fallbackHeight: number,
): { width: number; height: number } {
  return {
    width: Math.max(1, cue.sourceWidth || fallbackWidth || 1),
    height: Math.max(1, cue.sourceHeight || fallbackHeight || 1),
  };
}

function translate(x: number, y: number, width: number, height: number): string {
  return `translate(${(x / width) * 100}%, ${(y / height) * 100}%)`;
}

/** CSS custom properties that play one pointer cue over the preview frame. */
export function pointerMotionStyle(
  cue: CuaPreviewPointer,
  fallbackWidth: number,
  fallbackHeight: number,
  now = Date.now(),
): CSSProperties {
  const { width, height } = pointerSourceSize(cue, fallbackWidth, fallbackHeight);
  const elapsed = Math.max(0, now - cue.startedAt);
  return {
    "--from": translate(cue.fromX, cue.fromY, width, height),
    "--at": translate(cue.x, cue.y, width, height),
    "--delta": translate(cue.toX - cue.x, cue.toY - cue.y, width, height),
    "--begin": `${-elapsed}ms`,
    "--press": `${cue.travelMs - elapsed}ms`,
    "--travel": `${cue.travelMs}ms`,
    "--drag": `${cue.dragMs}ms`,
    "--hold": `${cue.holdMs}ms`,
  } as CSSProperties;
}

export function pointerIsDrag(cue: Pick<CuaPreviewPointer, "x" | "y" | "toX" | "toY">): boolean {
  return cue.toX !== cue.x || cue.toY !== cue.y;
}
