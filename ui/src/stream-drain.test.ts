import test from "node:test";
import assert from "node:assert/strict";
import { drainFrame, nextDrainLength } from "./stream-drain.ts";

test("paced output advances equally over 500ms at different refresh rates", () => {
  for (const hz of [30, 60, 90, 120, 144, 240]) {
    let shown = 0;
    let remainder = 0;
    const full = "x".repeat(240);
    for (let i = 0; i < hz / 2; i++) {
      ({ shown, remainder } = drainFrame(full, shown, 1000 / hz + remainder, { mode: "pace" }));
    }
    assert.equal(shown, 120);
  }
});

test("sub-frame deltas accumulate while the source keeps growing", () => {
  let shown = 0;
  let remainder = 0;
  for (let i = 1; i <= 20; i++) {
    const full = "x".repeat(i);
    ({ shown, remainder } = drainFrame(full, shown, 5 + remainder, { mode: "pace" }));
  }
  assert.equal(shown, 6);
});

test("a long frame catches up without dumping the entire backlog", () => {
  const full = "x".repeat(24);
  const next = drainFrame(full, 0, 1000, { mode: "pace" });
  assert.equal(next.shown, 3);
  assert.equal(drainFrame(full, next.shown, 1000 / 60 + next.remainder, { mode: "pace" }).shown, 4);
});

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

test("paced reveals a small buffer one character per frame", () => {
  assert.equal(nextDrainLength("x".repeat(24), 0, { mode: "pace" }), 1);
  assert.equal(nextDrainLength("x".repeat(10), 3, { mode: "pace" }), 4);
});

test("paced speeds up as the backlog grows", () => {
  assert.equal(nextDrainLength("x".repeat(25), 0, { mode: "pace" }), 2);
  assert.equal(nextDrainLength("x".repeat(81), 0, { mode: "pace" }), 4);
  assert.equal(nextDrainLength("x".repeat(241), 0, { mode: "pace" }), 8);
});

test("paced snaps a large backlog straight to the end", () => {
  assert.equal(nextDrainLength("x".repeat(1500), 0, { mode: "pace" }), 1500);
});

test("paced works through a batch over many frames without stalling", () => {
  const full = "x".repeat(60);
  let shown = 0;
  const advances: number[] = [];
  while (shown < full.length) {
    const next = nextDrainLength(full, shown, { mode: "pace" });
    assert.ok(next > shown, "each frame advances");
    assert.ok(next - shown <= 8, "each frame stays paced");
    advances.push(next - shown);
    shown = next;
  }
  assert.equal(shown, full.length);
  // It takes many more frames than the 6-frame catchup.
  assert.ok(advances.length > 6);
  assert.equal(advances[0], 2);
});

test("paced never splits an emoji surrogate pair", () => {
  assert.equal(nextDrainLength("a😀b", 1, { mode: "pace" }), 3);
});
