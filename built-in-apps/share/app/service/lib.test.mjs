import test from "node:test";
import assert from "node:assert/strict";
import { mkdtempSync, readFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { createRequire } from "node:module";

const require = createRequire(import.meta.url);
const Lib = require("./lib.js");

test("sanitizeFileName and uniqueName keep names inside the drop", () => {
  assert.equal(Lib.sanitizeFileName("C:\\\\temp\\\\a.txt"), "a.txt");
  assert.equal(Lib.uniqueName([], "notes.txt"), "notes.txt");
  assert.equal(Lib.uniqueName([{ name: "notes.txt" }], "notes.txt"), "notes (2).txt");
});

test("store pad last-write-wins and files replace the same name", () => {
  const root = mkdtempSync(join(tmpdir(), "share-"));
  try {
    const store = Lib.createStore(root);
    const first = store.writePad("hello");
    assert.equal(first.text, "hello");
    assert.equal(first.rev, 1);
    const second = store.writePad("world");
    assert.equal(second.rev, 2);
    assert.equal(store.readPad().text, "world");

    const meta = store.putFile("notes.txt", Buffer.from("one"), "text/plain");
    const again = store.putFile("notes.txt", Buffer.from("two"), "text/plain");
    assert.equal(meta.id, again.id);
    assert.equal(again.size, 3);
    const got = store.getFile(meta.id);
    assert.equal(got.body.toString("utf8"), "two");
    assert.equal(Lib.filePreview(got.meta, got.body).text, "two");

    store.deleteFile(meta.id);
    assert.equal(store.listFiles().length, 0);
    assert.throws(() => store.getFile(meta.id), /file not found/);

    const padFile = JSON.parse(readFileSync(join(root, "pad.json"), "utf8"));
    assert.equal(padFile.text, "world");
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
});

test("binary files are not inlined", () => {
  const root = mkdtempSync(join(tmpdir(), "share-"));
  try {
    const store = Lib.createStore(root);
    const body = Buffer.from([0, 1, 2, 3, 255]);
    const meta = store.putFile("blob.bin", body, "application/octet-stream");
    const got = store.getFile(meta.id);
    assert.equal(Lib.isProbablyText(got.body), false);
    assert.equal(Lib.filePreview(got.meta, got.body).encoding, "binary");
    assert.equal(Lib.filePreview(got.meta, got.body).text, undefined);
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
});
