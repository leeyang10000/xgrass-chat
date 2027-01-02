import test from "node:test";
import assert from "node:assert/strict";
import {
  VOICE_OFF,
  defaultVoiceForTtsCatalog,
  normalizeAsrCatalogId,
  normalizeTtsCatalogId,
  preferredAsrCatalogId,
  preferredTtsCatalogId,
  setVoiceCatalogPrefs,
  speakVoiceForCatalog,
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

test("preferred catalogs follow the last saved prefs", () => {
  setVoiceCatalogPrefs({ tts: "zhima-tts", asr: "sensevoice-small" });
  assert.equal(preferredTtsCatalogId(), "zhima-tts");
  assert.equal(preferredAsrCatalogId(), "sensevoice-small");
  setVoiceCatalogPrefs({ tts: "off", asr: "off" });
  assert.equal(preferredTtsCatalogId(), VOICE_OFF);
  assert.equal(preferredAsrCatalogId(), VOICE_OFF);
});
