import assert from "node:assert/strict";
import { describe, it } from "node:test";
import {
  cssPointFromPhysical,
  droppedFileErrorKey,
  droppedFileErrorKind,
  droppedFileName,
  fileDropAccepts,
  fileDropShowsOverlay,
  html5DropAttachesFiles,
  pointInRect,
  TAURI_DROP_MAX_BYTES,
} from "./fileDrop.ts";

const chat = { left: 240, right: 900, top: 42, bottom: 800 };
const app = { left: 900, right: 1280, top: 42, bottom: 800 };
const task = { left: 80, right: 1200, top: 24, bottom: 780 };

describe("pointInRect", () => {
  it("rejects a missing rect", () => {
    assert.equal(pointInRect(null, 10, 10), false);
  });

  it("includes the edges", () => {
    assert.equal(pointInRect(chat, 240, 42), true);
    assert.equal(pointInRect(chat, 900, 800), true);
    assert.equal(pointInRect(chat, 239, 100), false);
  });
});

describe("cssPointFromPhysical", () => {
  it("divides by the window scale factor", () => {
    assert.deepEqual(cssPointFromPhysical({ x: 1800, y: 300 }, 1.5), {
      x: 1200,
      y: 200,
    });
  });

  it("leaves 100% scale unchanged", () => {
    assert.deepEqual(cssPointFromPhysical({ x: 400, y: 80 }, 1), {
      x: 400,
      y: 80,
    });
  });
});

describe("fileDropShowsOverlay", () => {
  it("covers the chat column only", () => {
    const rects = { chat, app, task: null };
    assert.equal(fileDropShowsOverlay("chat", 500, 200, rects), true);
    assert.equal(fileDropShowsOverlay("chat", 1000, 200, rects), false);
    assert.equal(fileDropShowsOverlay("chat", 100, 200, rects), false);
  });

  it("hides the main overlay while the task popup is open", () => {
    const rects = { chat, app, task };
    assert.equal(fileDropShowsOverlay("chat", 500, 200, rects), false);
    assert.equal(fileDropShowsOverlay("task", 500, 200, rects), true);
    assert.equal(fileDropShowsOverlay("task", 40, 200, rects), false);
  });
});

describe("fileDropAccepts", () => {
  it("rejects the app pane and accepts the rest of the main window", () => {
    const rects = { chat, app, task: null };
    assert.equal(fileDropAccepts("chat", 1000, 200, rects), false);
    assert.equal(fileDropAccepts("chat", 100, 200, rects), true);
    assert.equal(fileDropAccepts("chat", 500, 200, rects), true);
  });

  it("keeps task drops inside the popup", () => {
    const rects = { chat, app, task };
    assert.equal(fileDropAccepts("task", 500, 200, rects), true);
    assert.equal(fileDropAccepts("task", 40, 200, rects), false);
    assert.equal(fileDropAccepts("chat", 500, 200, rects), false);
  });
});

describe("html5DropAttachesFiles", () => {
  it("defers to the native Tauri path", () => {
    assert.equal(html5DropAttachesFiles(true), false);
    assert.equal(html5DropAttachesFiles(false), true);
  });
});

describe("droppedFileErrorKind", () => {
  it("classifies the Tauri read errors", () => {
    assert.equal(droppedFileErrorKind("File is larger than 50 MB"), "too_large");
    assert.equal(droppedFileErrorKind(new Error("Dropped path is not a file")), "not_file");
    assert.equal(droppedFileErrorKind(new Error("File is empty")), "empty");
    assert.equal(droppedFileErrorKind("permission denied"), "read_failed");
  });

  it("picks a toast key and a display name from the path", () => {
    assert.equal(droppedFileErrorKey("too_large"), "composer.dropTooLarge");
    assert.equal(droppedFileErrorKey("not_file"), "composer.dropNotFile");
    assert.equal(droppedFileErrorKey("empty"), "composer.dropEmptyFile");
    assert.equal(droppedFileErrorKey("read_failed"), "composer.dropReadFailed");
    assert.equal(droppedFileName("C:\\Users\\a\\clip.mp4"), "clip.mp4");
    assert.equal(droppedFileName("/tmp/notes.txt"), "notes.txt");
    assert.equal(TAURI_DROP_MAX_BYTES, 50 * 1024 * 1024);
  });
});
