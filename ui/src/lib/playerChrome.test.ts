import test from "node:test";
import assert from "node:assert/strict";
import {
  DEFAULT_PLAYER_CHROME,
  PLAYER_CHROME_KEY,
  loadPlayerChrome,
  normalizePlayerChrome,
  savePlayerChrome,
} from "./playerChrome.ts";

test("normalizePlayerChrome fills defaults and rejects junk", () => {
  assert.deepEqual(normalizePlayerChrome(null), DEFAULT_PLAYER_CHROME);
  assert.deepEqual(normalizePlayerChrome({ mirror: true, ratio: "nope", playbackMode: "loop" }), {
    ...DEFAULT_PLAYER_CHROME,
    mirror: true,
  });
  assert.equal(normalizePlayerChrome({ ratio: "4:3", playbackMode: "continue" }).ratio, "4:3");
  assert.equal(normalizePlayerChrome({ playbackMode: "continue" }).playbackMode, "continue");
});

test("loadPlayerChrome round-trips through localStorage", () => {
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
    assert.deepEqual(loadPlayerChrome(), DEFAULT_PLAYER_CHROME);
    savePlayerChrome({
      ...DEFAULT_PLAYER_CHROME,
      loop: true,
      ratio: "16:9",
      hideBars: true,
    });
    const loaded = loadPlayerChrome();
    assert.equal(loaded.loop, true);
    assert.equal(loaded.ratio, "16:9");
    assert.equal(loaded.hideBars, true);
    assert.ok(store.has(PLAYER_CHROME_KEY));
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
});
