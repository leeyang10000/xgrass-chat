import assert from "node:assert/strict";
import { describe, it } from "node:test";
import {
  attachmentRefFromFile,
  fileFromLocalPath,
  localFileMeta,
  localFileSize,
  markLocalFile,
  osFilePath,
} from "./localAttachment.ts";

describe("localAttachment", () => {
  it("keeps the OS path off the empty blob", () => {
    const file = fileFromLocalPath("C:\\Videos\\clip.mp4", "clip.mp4", 2_000_000_000, "video/mp4");
    assert.equal(file.size, 0);
    assert.equal(localFileSize(file), 2_000_000_000);
    assert.equal(osFilePath(file), "C:\\Videos\\clip.mp4");
    assert.deepEqual(localFileMeta(file), {
      path: "C:\\Videos\\clip.mp4",
      size: 2_000_000_000,
    });
  });

  it("reads a native path property and markLocalFile", () => {
    const picked = new File(["x"], "a.mp4", { type: "video/mp4" });
    Object.defineProperty(picked, "path", { value: "/tmp/a.mp4" });
    assert.equal(osFilePath(picked), "/tmp/a.mp4");
    markLocalFile(picked, "/other/a.mp4", 12);
    assert.equal(osFilePath(picked), "/other/a.mp4");
    assert.equal(localFileSize(picked), 12);
  });

  it("keeps a Chinese filename path for stream media", () => {
    const path = "C:\\Videos\\第1季第03集.mp4";
    const file = fileFromLocalPath(path, "第1季第03集.mp4", 9_000_000_000, "video/mp4");
    assert.equal(osFilePath(file), path);
    assert.equal(file.size, 0);
    assert.equal(localFileSize(file), 9_000_000_000);
  });

  it("puts the OS path on the transcript chip instead of an empty blob URL", () => {
    const path = "C:\\Videos\\第1季第04集.mp4";
    const file = fileFromLocalPath(path, "第1季第04集.mp4", 4_000_000_000, "video/mp4");
    const ref = attachmentRefFromFile(file);
    assert.equal(ref.path, path);
    assert.equal(ref.size, 4_000_000_000);
    assert.equal(ref.previewUrl, undefined);
  });
});
