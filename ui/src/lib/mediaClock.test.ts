import test from "node:test";
import assert from "node:assert/strict";
import { formatMediaClock, formatPlaybackRate, formatSpeedLabel } from "./mediaClock.ts";
import { playlistDurationSeconds, resolveMediaDuration } from "./mediaDuration.ts";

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

test("speed menu labels keep one decimal on whole rates", () => {
  assert.equal(formatSpeedLabel(2), "2.0x");
  assert.equal(formatSpeedLabel(1), "1.0x");
  assert.equal(formatSpeedLabel(1.25), "1.25x");
  assert.equal(formatSpeedLabel(0.5), "0.5x");
});

test("playlist duration prefers the xgrass tag then EXTINF sum", () => {
  assert.equal(
    playlistDurationSeconds("#EXTM3U\n#EXTINF:2.0,\nseg.ts\n#EXTINF:1.5,\nseg2.ts\n"),
    3.5,
  );
  assert.equal(
    playlistDurationSeconds("#EXTM3U\n#EXT-X-XGRASS-DURATION:12.25\n#EXTINF:2.0,\nseg.ts\n"),
    12.25,
  );
  assert.equal(playlistDurationSeconds("#EXTM3U\n"), 0);
});

test("resolved duration ignores NaN live clocks and keeps the largest finite value", () => {
  assert.equal(
    resolveMediaDuration({
      mediaDuration: Number.POSITIVE_INFINITY,
      seekableEnd: 4,
      playlistDuration: 12,
      current: 5,
    }),
    12,
  );
  assert.equal(resolveMediaDuration({ mediaDuration: Number.NaN, current: 0 }), 0);
});
