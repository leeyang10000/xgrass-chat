import test from "node:test";
import assert from "node:assert/strict";
import {
  pointerIsDrag,
  pointerMotionStyle,
  pointerSourceSize,
} from "./cuaPreviewPointer.ts";
import type { CuaPreviewPointer } from "../desktopBridge";

function cue(overrides: Partial<CuaPreviewPointer> = {}): CuaPreviewPointer {
  return {
    sequence: 1,
    startedAt: 1_000,
    reducedMotion: false,
    fromX: 0,
    fromY: 0,
    x: 100,
    y: 50,
    toX: 100,
    toY: 50,
    travelMs: 200,
    dragMs: 0,
    clicks: 1,
    holdMs: 80,
    sourceWidth: 800,
    sourceHeight: 400,
    ...overrides,
  };
}

test("pointer source size falls back to the preview box", () => {
  assert.deepEqual(pointerSourceSize(cue(), 16, 9), { width: 800, height: 400 });
  assert.deepEqual(
    pointerSourceSize(cue({ sourceWidth: 0, sourceHeight: 0 }), 320, 180),
    { width: 320, height: 180 },
  );
});

test("pointer motion maps window pixels onto the overlay", () => {
  const style = pointerMotionStyle(cue(), 16, 9, 1_000);
  assert.equal(style["--from"], "translate(0%, 0%)");
  assert.equal(style["--at"], "translate(12.5%, 12.5%)");
  assert.equal(style["--begin"], "0ms");
  assert.equal(style["--travel"], "200ms");
  assert.equal(pointerIsDrag(cue()), false);
  assert.equal(pointerIsDrag(cue({ toX: 400, toY: 200 })), true);
});

test("late mounts join the gesture clock with a negative delay", () => {
  const style = pointerMotionStyle(cue({ startedAt: 900 }), 16, 9, 1_000);
  assert.equal(style["--begin"], "-100ms");
  assert.equal(style["--press"], "100ms");
});
