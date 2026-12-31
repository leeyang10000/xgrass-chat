import test from "node:test";
import assert from "node:assert/strict";
import {
  parseBilibiliXml,
  parseDanmakuJson,
  parseDanmakuSource,
} from "./mediaDanmaku.ts";

const XML = `<?xml version="1.0"?>
<i>
  <d p="1.5,1,25,16777215,0,0,0,0">hello</d>
  <d p="3,5,25,16711680,0,0,0,0">top &amp; &lt;b&gt;red&lt;/b&gt;</d>
  <d p="4,4,25,255,0,0,0,0">bottom</d>
</i>`;

const JSON_ROWS = `[[1.5,0,16777215,"u","hello"],[3,1,16711680,"u","top"]]`;

test("parses bilibili xml comments including entities and modes", () => {
  const items = parseBilibiliXml(XML);
  assert.equal(items.length, 3);
  assert.equal(items[0]?.text, "hello");
  assert.equal(items[0]?.time, 1.5);
  assert.equal(items[0]?.mode, "scroll");
  assert.equal(items[1]?.mode, "top");
  assert.equal(items[1]?.text, "top & red");
  assert.equal(items[1]?.color, 0xff0000);
  assert.equal(items[2]?.mode, "bottom");
});

test("parses dplayer json rows", () => {
  const items = parseDanmakuJson(JSON_ROWS);
  assert.equal(items.length, 2);
  assert.equal(items[1]?.mode, "top");
  assert.equal(items[1]?.color, 0xff0000);
});

test("parseDanmakuSource follows the hint", () => {
  assert.equal(parseDanmakuSource(XML, "sidecar:xml")[0]?.text, "hello");
  assert.equal(parseDanmakuSource(JSON_ROWS, "sidecar:json")[1]?.mode, "top");
});
