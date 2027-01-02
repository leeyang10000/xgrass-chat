import assert from "node:assert/strict";
import test from "node:test";
import { VOICE_OFF } from "./voiceCatalog.ts";
import {
  DEFAULT_VOICE_PREFS,
  loadVoicePrefs,
  normalizeVoicePrefs,
  resetVoicePrefsCache,
  saveVoicePrefs,
  VOICE_PREFS_KEY,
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

test("normalizeVoicePrefs stays local, off by default, and migrates legacy autoTts", () => {
  assert.deepEqual(normalizeVoicePrefs(null), DEFAULT_VOICE_PREFS);
  assert.equal(normalizeVoicePrefs({ autoTts: true }).autoTtsModel, "mili-tts");
  assert.equal(normalizeVoicePrefs({ autoTtsModel: "zhima-tts" }).autoTtsModel, "zhima-tts");
  assert.equal(normalizeVoicePrefs({ autoAsrModel: "sensevoice-small" }).autoAsrModel, "sensevoice-small");
  assert.equal(normalizeVoicePrefs({ autoAsrSend: true }).autoAsrSend, true);
  assert.equal(normalizeVoicePrefs({ autoTtsModel: "nope" }).autoTtsModel, VOICE_OFF);
});

test("saveVoicePrefs round-trips through localStorage and does not touch host settings", () => {
  withLocalStorage(() => {
    resetVoicePrefsCache();
    const saved = saveVoicePrefs({
      autoTtsModel: "lvdou-tts",
      autoAsrModel: "sensevoice-small",
      autoAsrSend: true,
    });
    assert.equal(saved.autoTtsModel, "lvdou-tts");
    assert.equal(loadVoicePrefs().autoAsrSend, true);
    const raw = localStorage.getItem(VOICE_PREFS_KEY);
    assert.ok(raw);
    assert.equal(JSON.parse(raw).autoTtsModel, "lvdou-tts");
  });
});
