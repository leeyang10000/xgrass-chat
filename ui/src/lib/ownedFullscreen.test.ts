import test from "node:test";
import assert from "node:assert/strict";
import { createOwnedFullscreen } from "./ownedFullscreen.ts";

function fakeWindow(initial = false) {
  let fullscreen = initial;
  return {
    isFullscreen: async () => fullscreen,
    setFullscreen: async (on: boolean) => {
      fullscreen = on;
    },
    get: () => fullscreen,
  };
}

test("enter owns the window and exit restores it", async () => {
  const win = fakeWindow(false);
  const seen: boolean[] = [];
  const owned = createOwnedFullscreen({
    enabled: true,
    windowApi: win,
    onChange: (active) => seen.push(active),
  });
  assert.equal(await owned.enter(), true);
  assert.equal(win.get(), true);
  assert.equal(owned.isActive(), true);
  await owned.exit();
  assert.equal(win.get(), false);
  assert.equal(owned.isActive(), false);
  assert.deepEqual(seen, [true, false]);
});

test("does not exit a window that was already fullscreen", async () => {
  const win = fakeWindow(true);
  const owned = createOwnedFullscreen({ enabled: true, windowApi: win });
  assert.equal(await owned.enter(), true);
  assert.equal(win.get(), true);
  await owned.exit();
  assert.equal(win.get(), true);
  assert.equal(owned.isActive(), false);
});

test("failed enter leaves the player out of fullscreen", async () => {
  const owned = createOwnedFullscreen({
    enabled: true,
    windowApi: {
      isFullscreen: async () => false,
      setFullscreen: async () => {
        throw new Error("denied");
      },
    },
  });
  assert.equal(await owned.enter(), false);
  assert.equal(owned.isActive(), false);
});

test("toggle and dispose restore an owned fullscreen window", async () => {
  const win = fakeWindow(false);
  const owned = createOwnedFullscreen({ enabled: true, windowApi: win });
  assert.equal(await owned.toggle(), true);
  assert.equal(await owned.toggle(), false);
  assert.equal(win.get(), false);
  assert.equal(await owned.toggle(), true);
  await owned.dispose();
  assert.equal(win.get(), false);
});

test("syncFromWindow drops layout when the OS left fullscreen", async () => {
  let fullscreen = true;
  const owned = createOwnedFullscreen({
    enabled: true,
    windowApi: {
      isFullscreen: async () => fullscreen,
      setFullscreen: async (on) => {
        fullscreen = on;
      },
    },
  });
  await owned.enter();
  fullscreen = false;
  await owned.syncFromWindow();
  assert.equal(owned.isActive(), false);
});
