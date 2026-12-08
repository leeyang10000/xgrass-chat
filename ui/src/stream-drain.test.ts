import test from "node:test";
import assert from "node:assert/strict";
import { nextDrainLength } from "./stream-drain.ts";

test("a finished source stays at its full length", () => {
  assert.equal(nextDrainLength("hello", 5), 5);
  assert.equal(nextDrainLength("", 0), 0);
});

test("a backend batch advances every frame and eventually finishes", () => {
  const full = "x".repeat(24);
  let shown = 0;
  const advances: number[] = [];
  while (shown < full.length) {
    const next = nextDrainLength(full, shown);
    assert.ok(next > shown, "each frame advances");
    advances.push(next - shown);
    shown = next;
  }
  assert.equal(shown, full.length);
  // The first frame consumes ceil(total / catchUpFrames) = 4 of the batch.
  assert.equal(advances[0], 4);
});

test("one frame never advances by more than the cap", () => {
  assert.equal(nextDrainLength("x".repeat(1000), 0), 48);
});

test("a large backlog snaps straight to the end", () => {
  assert.equal(nextDrainLength("x".repeat(2000), 0), 2000);
});

test("the shown position is clamped to the source", () => {
  assert.equal(nextDrainLength("abc", 99), 3);
  assert.equal(
    nextDrainLength("abc", -1, { catchUpFrames: 10, maxStepPerFrame: 1 }),
    1,
  );
});

test("a step never splits an emoji surrogate pair", () => {
  // "a😀b": indices 0 "a", 1-2 the surrogate pair, 3 "b".
  assert.equal(
    nextDrainLength("a😀b", 0, { catchUpFrames: 1, maxStepPerFrame: 2 }),
    3,
  );
});
