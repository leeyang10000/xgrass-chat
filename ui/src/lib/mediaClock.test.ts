import test from "node:test";
import assert from "node:assert/strict";
import { formatMediaClock, formatPlaybackRate } from "./mediaClock.ts";

test("media clock pads minutes and drops hours under 60 minutes", () => {
  assert.equal(formatMediaClock(0), "00:00");
  assert.equal(formatMediaClock(217), "03:37");
  assert.equal(formatMediaClock(624), "10:24");
  assert.equal(formatMediaClock(3661), "1:01:01");
  assert.equal(formatMediaClock(Number.NaN), "00:00");
});

test("playback rate label keeps a trailing x", () => {
  assert.equal(formatPlaybackRate(1), "1x");
  assert.equal(formatPlaybackRate(1.5), "1.5x");
});
