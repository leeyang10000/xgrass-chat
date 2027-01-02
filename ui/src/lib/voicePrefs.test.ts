import assert from "node:assert/strict";
import test from "node:test";
import {
  DEFAULT_VOICE_PREFS,
  loadVoicePrefs,
  normalizeVoicePrefs,
  resetVoicePrefsCache,
  saveVoicePrefs,
  VOICE_PREFS_KEY,
  voiceModelsToStart,
} from "./voicePrefs.ts";

function withLocalStorage(run: () => void) {
  const store = new Map<string, string>();
  const previous = (globalThis as { localStorage?: unknown }).localStorage;
  Object.defineProperty(globalThis, "localStorage", {
    configurable: true,
    value: {
      getItem: (key: string) => store.get(key) ?? null,
      setItem: (key: string, value: string) => {
        store.set(key, value);
      },
      removeItem: (key: string) => {
        store.delete(key);
      },
    },
  });
  try {
    run();
    return store;
  } finally {
    if (previous === undefined) {
      Reflect.deleteProperty(globalThis, "localStorage");
    } else {
      Object.defineProperty(globalThis, "localStorage", {
        configurable: true,
        value: previous,
      });
    }
  }
}

test("normalizeVoicePrefs defaults to off with the default models", () => {
  assert.deepEqual(normalizeVoicePrefs(null), DEFAULT_VOICE_PREFS);
  assert.equal(DEFAULT_VOICE_PREFS.autoTts, false);
  assert.equal(DEFAULT_VOICE_PREFS.ttsModel, "mili-tts");
  assert.equal(DEFAULT_VOICE_PREFS.autoAsr, false);
  assert.equal(DEFAULT_VOICE_PREFS.asrModel, "sensevoice-small");
  assert.equal(normalizeVoicePrefs({ ttsModel: "nope" }).ttsModel, "mili-tts");
});

test("normalizeVoicePrefs migrates legacy combined settings", () => {
  assert.deepEqual(normalizeVoicePrefs({ autoTts: true }), { ...DEFAULT_VOICE_PREFS, autoTts: true });
  assert.deepEqual(
    normalizeVoicePrefs({ autoTtsModel: "zhima-tts", autoAsrModel: "sensevoice-small", autoAsrSend: true }),
    { autoTts: true, ttsModel: "zhima-tts", autoAsr: true, asrModel: "sensevoice-small", autoAsrSend: true },
  );
  assert.deepEqual(normalizeVoicePrefs({ autoTtsModel: "off", autoAsrModel: "nope" }), DEFAULT_VOICE_PREFS);
});

test("saveVoicePrefs keeps the chosen model while auto mode is off", () => {
  withLocalStorage(() => {
    resetVoicePrefsCache();
    const prefs = { ...DEFAULT_VOICE_PREFS, ttsModel: "lvdou-tts", autoAsr: true, autoAsrSend: true };
    assert.deepEqual(saveVoicePrefs(prefs), prefs);
    const raw = localStorage.getItem(VOICE_PREFS_KEY);
    assert.ok(raw);
    assert.equal(JSON.parse(raw).ttsModel, "lvdou-tts");
    resetVoicePrefsCache();
    assert.deepEqual(loadVoicePrefs(), prefs);
  });
});

test("voiceModelsToStart only starts newly enabled or switched engines", () => {
  const off = DEFAULT_VOICE_PREFS;
  const on = { ...off, autoTts: true };
  assert.deepEqual(voiceModelsToStart(off, { ...off, ttsModel: "zhima-tts" }), { tts: false, asr: false });
  assert.deepEqual(voiceModelsToStart(off, on), { tts: true, asr: false });
  assert.deepEqual(voiceModelsToStart(on, { ...on, ttsModel: "zhima-tts" }), { tts: true, asr: false });
  assert.deepEqual(voiceModelsToStart(on, { ...on, autoAsrSend: true }), { tts: false, asr: false });
  assert.deepEqual(voiceModelsToStart(on, { ...on, autoAsr: true }), { tts: false, asr: true });
  assert.deepEqual(voiceModelsToStart(on, off), { tts: false, asr: false });
});
