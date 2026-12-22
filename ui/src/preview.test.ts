import test from "node:test";
import assert from "node:assert/strict";
import {
  hasImageExtension,
  isHtmlPreviewLang,
  isImageFile,
  previewKind,
} from "./preview.ts";

test("previewKind maps every image format to the image renderer", () => {
  for (const extension of ["png", "jpeg", "webp", "svg", "ico", "jpg", "gif", "bmp", "avif"]) {
    assert.equal(previewKind(`file.${extension}`), "image", extension);
  }
});

test("previewKind keeps the other renderers", () => {
  assert.equal(previewKind("report.pdf"), "pdf");
  assert.equal(previewKind("track.mp3"), "audio");
  assert.equal(previewKind("clip.mp4"), "video");
  assert.equal(previewKind("notes.md"), "text");
  assert.equal(previewKind("archive.zip"), "file");
});

test("previewKind keeps html and markdown renderable as text", () => {
  assert.equal(previewKind("page.html"), "text");
  assert.equal(previewKind("page.htm"), "text");
  assert.equal(previewKind("notes.md"), "text");
  assert.equal(previewKind("notes.markdown"), "text");
});

test("isHtmlPreviewLang recognizes html and htm fence info strings", () => {
  assert.equal(isHtmlPreviewLang("html"), true);
  assert.equal(isHtmlPreviewLang("HTM"), true);
  assert.equal(isHtmlPreviewLang("HTML"), true);
  assert.equal(isHtmlPreviewLang("js"), false);
  assert.equal(isHtmlPreviewLang(undefined), false);
  assert.equal(isHtmlPreviewLang("markdown"), false);
});

test("image detection is shared across names and File objects", () => {
  assert.equal(hasImageExtension("/Users/me/角色设定一览.png"), true);
  assert.equal(hasImageExtension("/Users/me/photo.webp?size=2"), true);
  assert.equal(hasImageExtension("/Users/me/report.pdf"), false);
  assert.equal(hasImageExtension("/Users/me/no-extension"), false);
  assert.equal(isImageFile(new File(["x"], "shot.ico", { type: "" })), true);
  assert.equal(isImageFile(new File(["x"], "raw.bin", { type: "image/png" })), true);
});
