import assert from "node:assert/strict";
import test from "node:test";
import { fittedImageSize } from "./imageLightbox.ts";

test("a 4K frame is contained without upscaling at zoom 1", () => {
  assert.deepEqual(fittedImageSize(3840, 2160, 1600, 900, 1), {
    width: 1600,
    height: 900,
  });
});

test("a 720p frame smaller than the stage stays at native size", () => {
  assert.deepEqual(fittedImageSize(1280, 720, 1600, 900, 1), {
    width: 1280,
    height: 720,
  });
});

test("zoom 2 of a 4K frame is still below native so it can stay sharp", () => {
  assert.deepEqual(fittedImageSize(3840, 2160, 1600, 900, 2), {
    width: 3200,
    height: 1800,
  });
});

test("rejects empty geometry", () => {
  assert.equal(fittedImageSize(0, 720, 1600, 900, 1), null);
  assert.equal(fittedImageSize(1280, 720, 0, 900, 1), null);
  assert.equal(fittedImageSize(1280, 720, 1600, 900, 0), null);
});
