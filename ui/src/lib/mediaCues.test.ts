import test from "node:test";
import assert from "node:assert/strict";
import {
  activeCueIndex,
  defaultCueTrack,
  lyricsWindow,
  parseCueSource,
  parseLrc,
  parseSrt,
  parseWebVtt,
  sidecarExtOf,
} from "./mediaCues.ts";

const VTT = `WEBVTT

00:00:01.000 --> 00:00:04.000
Hello

00:00:05.000 --> 00:00:08.500
World
`;

const SRT = `1
00:00:01,000 --> 00:00:04,000
Hello

2
00:00:05,000 --> 00:00:08,500
World
`;

const LRC = `[00:01.00]Hello
[00:05.00]World
[01:18.50]第三行
`;

test("parses webvtt srt and lrc into timed cues", () => {
  const vtt = parseWebVtt(VTT);
  assert.equal(vtt.length, 2);
  assert.equal(vtt[0]?.text, "Hello");
  assert.equal(vtt[0]?.start, 1);
  assert.equal(vtt[1]?.end, 8.5);

  const srt = parseSrt(SRT);
  assert.equal(srt[1]?.text, "World");
  assert.equal(srt[1]?.start, 5);

  const lrc = parseLrc(LRC);
  assert.equal(lrc.length, 3);
  assert.equal(lrc[1]?.end, 78.5);
  assert.equal(lrc[2]?.text, "第三行");
  assert.equal(lrc[2]?.end, Number.POSITIVE_INFINITY);
});

test("parseCueSource picks a format from the hint or payload", () => {
  assert.equal(parseCueSource(VTT, "clip.vtt")[0]?.text, "Hello");
  assert.equal(parseCueSource(SRT, "clip.srt")[1]?.start, 5);
  assert.equal(parseCueSource(LRC, "song.lrc")[2]?.start, 78.5);
  assert.equal(parseCueSource(LRC, "sidecar:lrc")[0]?.text, "Hello");
});

test("active cue and lyrics window follow currentTime", () => {
  const cues = parseLrc(LRC);
  assert.equal(activeCueIndex(cues, 0.5), -1);
  assert.equal(activeCueIndex(cues, 1), 0);
  assert.equal(activeCueIndex(cues, 5), 1);
  assert.equal(activeCueIndex(cues, 90), 2);
  const window = lyricsWindow(cues, 5);
  assert.equal(window.previous, "Hello");
  assert.equal(window.current, "World");
  assert.equal(window.next, "第三行");
});

test("default track prefers sidecar and sidecar ids stay in the whitelist", () => {
  const embedded = { id: "embedded:0", kind: "embedded" as const, label: "eng" };
  const sidecar = { id: "sidecar:lrc", kind: "sidecar" as const, label: "LRC" };
  assert.equal(defaultCueTrack([embedded, sidecar])?.id, "sidecar:lrc");
  assert.equal(defaultCueTrack([embedded])?.id, "embedded:0");
  assert.equal(sidecarExtOf("sidecar:vtt"), "vtt");
  assert.equal(sidecarExtOf("sidecar:srt"), "srt");
  assert.equal(sidecarExtOf("sidecar:lrc"), "lrc");
  assert.equal(sidecarExtOf("sidecar:xml"), "xml");
  assert.equal(sidecarExtOf("sidecar:json"), "json");
  assert.equal(sidecarExtOf("sidecar:txt"), null);
  assert.equal(sidecarExtOf("sidecar:vtt/../../secret"), null);
  assert.equal(sidecarExtOf("embedded:0"), null);
});
