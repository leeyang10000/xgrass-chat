import assert from "node:assert/strict";
import test from "node:test";
import {
  cssPixelSize,
  fittedImageSize,
  MAX_ZOOM,
  MIN_ZOOM,
  zoomFromWheelDelta,
} from "./imageLightbox.ts";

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

test("css pixel size maps one device pixel to one source pixel", () => {
  assert.deepEqual(cssPixelSize(3024, 1964, 2), { width: 1512, height: 982 });
  assert.deepEqual(cssPixelSize(1280, 720, 1), { width: 1280, height: 720 });
});

test("wheel zoom follows pixel delta instead of jumping 15% per event", () => {
  const start = 1;
  const small = zoomFromWheelDelta(start, 8, 0);
  const large = zoomFromWheelDelta(start, 80, 0);
  assert.ok(small < start);
  assert.ok(large < small);
  assert.ok(start - small < 0.03);
  const inZoom = zoomFromWheelDelta(start, -40, 0);
  assert.ok(inZoom > start);
  assert.equal(zoomFromWheelDelta(MAX_ZOOM, -800, 0), MAX_ZOOM);
  assert.equal(zoomFromWheelDelta(MIN_ZOOM, 800, 0), MIN_ZOOM);
});
