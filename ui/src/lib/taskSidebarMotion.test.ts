import assert from "node:assert/strict";
import test from "node:test";
import {
  clamp01,
  isSidebarSwipeIgnoreTarget,
  sidebarOverlayActive,
  sidebarProgressFromDrag,
  sidebarShouldOpen,
  sidebarSwipeMayStart,
} from "./taskSidebarMotion.ts";

test("sidebarProgressFromDrag follows the finger from either rest state", () => {
  assert.equal(sidebarProgressFromDrag(false, 140, 280), 0.5);
  assert.equal(sidebarProgressFromDrag(true, -140, 280), 0.5);
  assert.equal(sidebarProgressFromDrag(false, -40, 280), 0);
  assert.equal(sidebarProgressFromDrag(true, 40, 280), 1);
  assert.equal(sidebarProgressFromDrag(false, 10, 0), 0);
});

test("sidebarShouldOpen uses velocity then the midpoint", () => {
  assert.equal(sidebarShouldOpen(0.2, 800), true);
  assert.equal(sidebarShouldOpen(0.8, -800), false);
  assert.equal(sidebarShouldOpen(0.6, 0), true);
  assert.equal(sidebarShouldOpen(0.4, 0), false);
});

test("sidebarSwipeMayStart only opens from the left edge", () => {
  assert.equal(sidebarSwipeMayStart(false, 12), true);
  assert.equal(sidebarSwipeMayStart(false, 40), false);
  assert.equal(sidebarSwipeMayStart(true, 200), true);
});

test("sidebarOverlayActive reads the media query", () => {
  assert.equal(sidebarOverlayActive({ matches: true }), true);
  assert.equal(sidebarOverlayActive({ matches: false }), false);
});

test("clamp01 and ignore targets", () => {
  assert.equal(clamp01(1.4), 1);
  assert.equal(clamp01(-0.2), 0);
  assert.equal(isSidebarSwipeIgnoreTarget(null), false);
});
