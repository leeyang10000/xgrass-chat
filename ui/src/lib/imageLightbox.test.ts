import assert from "node:assert/strict";
import test from "node:test";
import {
  cssPixelSize,
  fittedImageSize,
  MAX_ZOOM,
  MIN_ZOOM,
  pointerCentroid,
  pointerSpan,
  zoomAroundPoint,
  zoomFromPinchRatio,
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

test("successive wheel ticks compound instead of replacing", () => {
  let zoom = 1;
  for (let i = 0; i < 20; i += 1) zoom = zoomFromWheelDelta(zoom, -8, 0);
  const once = zoomFromWheelDelta(1, -8, 0);
  assert.ok(zoom > once);
  assert.ok(zoom > 1.3);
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

test("ctrl-wheel pinch is 1:1-ish: one modest pinch covers a useful range", () => {
  const start = 1;
  const ctrlTick = zoomFromWheelDelta(start, 8, 0, true);
  const wheelTick = zoomFromWheelDelta(start, 8, 0, false);
  assert.ok(ctrlTick < wheelTick);
  let zoom = 1;
  for (let i = 0; i < 40; i += 1) zoom = zoomFromWheelDelta(zoom, -10, 0, true);
  assert.ok(zoom > 1.4);
  assert.ok(zoom <= MAX_ZOOM);
});

test("pinch zoom follows finger span ratio", () => {
  assert.equal(zoomFromPinchRatio(1, 2), 2);
  assert.equal(zoomFromPinchRatio(2, 1.5), 3);
  assert.equal(zoomFromPinchRatio(1, 0), 1);
  assert.equal(zoomFromPinchRatio(4, 8), MAX_ZOOM);
  assert.equal(zoomFromPinchRatio(1, 0.01), MIN_ZOOM);
});

test("zoom around a point keeps that stage point fixed", () => {
  const next = zoomAroundPoint({ zoom: 1, x: 0, y: 0 }, 2, 40, -20);
  assert.equal(next.zoom, 2);
  assert.equal(next.x, -40);
  assert.equal(next.y, 20);
});

test("pointer span and centroid match the two fingers", () => {
  assert.equal(pointerSpan({ x: 0, y: 0 }, { x: 80, y: 0 }), 80);
  assert.deepEqual(pointerCentroid({ x: 0, y: 10 }, { x: 40, y: 50 }), { x: 20, y: 30 });
});
