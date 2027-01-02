import test from "node:test";
import assert from "node:assert/strict";
import {
  VOICE_OFF,
  defaultVoiceForTtsCatalog,
  normalizeAsrCatalogId,
  normalizeTtsCatalogId,
  resolveAsrCatalogId,
  resolveTtsCatalogId,
  speakVoiceForCatalog,
  ttsStatusForCatalog,
} from "./voiceCatalog.ts";

test("normalizes voice catalog ids and off", () => {
  assert.equal(normalizeTtsCatalogId(""), VOICE_OFF);
  assert.equal(normalizeTtsCatalogId("off"), VOICE_OFF);
  assert.equal(normalizeTtsCatalogId("nope"), VOICE_OFF);
  assert.equal(normalizeTtsCatalogId("zhima-tts"), "zhima-tts");
  assert.equal(normalizeAsrCatalogId("sensevoice-small"), "sensevoice-small");
  assert.equal(normalizeAsrCatalogId("mili-tts"), VOICE_OFF);
  assert.equal(defaultVoiceForTtsCatalog("zhima-tts"), "zhima");
  assert.equal(defaultVoiceForTtsCatalog("lvdou-tts"), "lvdou");
  assert.equal(defaultVoiceForTtsCatalog("mili-tts"), "suqing");
});

test("speak keeps the selected knob when it belongs to that catalog", () => {
  assert.equal(speakVoiceForCatalog("lvdou-tts", "robot"), "robot");
  assert.equal(speakVoiceForCatalog("lvdou-tts", "child"), "child");
  assert.equal(speakVoiceForCatalog("lvdou-tts", "suqing"), "lvdou");
  assert.equal(speakVoiceForCatalog("mili-tts", "linxi"), "linxi");
  assert.equal(speakVoiceForCatalog("mili-tts", "robot"), "suqing");
  assert.equal(speakVoiceForCatalog(VOICE_OFF, "robot"), "robot");
  assert.equal(speakVoiceForCatalog("off", "zhima"), "zhima");
});

test("selected catalogs fall back to the default model", () => {
  assert.equal(resolveTtsCatalogId("zhima-tts"), "zhima-tts");
  assert.equal(resolveTtsCatalogId("off"), "mili-tts");
  assert.equal(resolveTtsCatalogId(undefined), "mili-tts");
  assert.equal(resolveAsrCatalogId("nope"), "sensevoice-small");
});

test("tts probe only counts the selected engine", () => {
  const status = {
    engine: "mili-tts",
    loaded: true,
    ready: true,
    engines: [{ engine: "mili-tts", loaded: true, ready: true }],
  };
  assert.equal(ttsStatusForCatalog(status, "mili-tts").loaded, true);
  assert.equal(ttsStatusForCatalog(status, "zhima-tts").loaded, false);
  assert.equal(ttsStatusForCatalog({ engine: "mili-tts", loaded: true }, "mili-tts").ready, true);
  assert.equal(ttsStatusForCatalog({ engine: "mili-tts", loaded: false, engines: [] }, "mili-tts").ready, false);
});
