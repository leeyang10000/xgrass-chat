import assert from 'node:assert/strict'
import test from 'node:test'
import {
  boundsAt,
  clamp,
  CROP_HEADER_BYTES,
  encodeCropRequest,
  hitHandle,
  mosaicGrid,
  moveRect,
  pixelCrop,
  resizeRect,
  selectionFromDrag,
  topmostRectAt,
  type Rect,
  type ZRect,
} from './screenshot-tools.ts'

const monitor: Rect = { x: 0, y: 0, width: 1920, height: 1080 }

test('clamp keeps values inside, even inverted ranges', () => {
  assert.equal(clamp(5, 0, 10), 5)
  assert.equal(clamp(-5, 0, 10), 0)
  assert.equal(clamp(50, 0, 10), 10)
  assert.equal(clamp(3, 10, 0), 10)
})

test('a reverse drag produces the same selection as a forward one', () => {
  const forward = selectionFromDrag({ x: 100, y: 120 }, { x: 400, y: 420 }, monitor)
  const backward = selectionFromDrag({ x: 400, y: 420 }, { x: 100, y: 120 }, monitor)
  assert.deepEqual(forward, { x: 100, y: 120, width: 300, height: 300 })
  assert.deepEqual(backward, forward)
})

test('selection is clamped to the monitor the drag started on', () => {
  const right = { x: 1920, y: 0, width: 1280, height: 1024 }
  const start = { x: 2000, y: 100 }
  const rect = selectionFromDrag(start, { x: 3600, y: -50 }, right)
  assert.deepEqual(rect, { x: 2000, y: 0, width: 1200, height: 100 })
  assert.equal(rect.x + rect.width <= right.x + right.width, true)

  // Dragging left off the monitor edge does not leak onto the other screen.
  const clamped = selectionFromDrag({ x: 400, y: 400 }, { x: -200, y: 300 }, monitor)
  assert.deepEqual(clamped, { x: 0, y: 300, width: 400, height: 100 })
})

test('moving a selection stops at the monitor edges', () => {
  const selection: Rect = { x: 100, y: 100, width: 400, height: 300 }
  assert.deepEqual(moveRect(selection, 50, 20, monitor), {
    x: 150,
    y: 120,
    width: 400,
    height: 300,
  })
  assert.deepEqual(moveRect(selection, 5000, 5000, monitor), {
    x: 1520,
    y: 780,
    width: 400,
    height: 300,
  })
  assert.deepEqual(moveRect(selection, -5000, -5000, monitor), {
    x: 0,
    y: 0,
    width: 400,
    height: 300,
  })
})

test('resizing keeps the opposite edge and the minimum size', () => {
  const selection: Rect = { x: 100, y: 100, width: 200, height: 200 }
  assert.deepEqual(resizeRect(selection, 'se', 40, 30, monitor), {
    x: 100,
    y: 100,
    width: 240,
    height: 230,
  })
  assert.deepEqual(resizeRect(selection, 'nw', 30, 30, monitor), {
    x: 130,
    y: 130,
    width: 170,
    height: 170,
  })
  // Shrinking past the minimum only clamps the dragged edge.
  const tiny = resizeRect(selection, 'se', -500, -500, monitor, 12)
  assert.deepEqual(tiny, { x: 100, y: 100, width: 12, height: 12 })
  // Growing past the screen clamps to the monitor.
  const grown = resizeRect(selection, 'se', 5000, 5000, monitor)
  assert.deepEqual(grown, { x: 100, y: 100, width: 1820, height: 980 })
})

test('handle hit-testing prefers corners and ignores the middle', () => {
  const selection: Rect = { x: 100, y: 100, width: 300, height: 200 }
  assert.equal(hitHandle({ x: 101, y: 101 }, selection), 'nw')
  assert.equal(hitHandle({ x: 398, y: 302 }, selection), 'se')
  assert.equal(hitHandle({ x: 250, y: 99 }, selection), 'n')
  assert.equal(hitHandle({ x: 401, y: 200 }, selection), 'e')
  assert.equal(hitHandle({ x: 250, y: 200 }, selection), null)
})

test('topmostRectAt follows Z order before area, then the innermost control', () => {
  const screen: ZRect = { x: 0, y: 0, width: 1920, height: 1080, z: 2 }
  const background: ZRect = { x: 100, y: 100, width: 800, height: 600, z: 1 }
  const foreground: ZRect = { x: 0, y: 0, width: 1920, height: 1080, z: 0 }

  // The full-screen foreground window covers the smaller background window:
  // a covered window must never win just because its rectangle is smaller.
  assert.deepEqual(topmostRectAt([foreground, background], { x: 200, y: 200 }), foreground)
  assert.deepEqual(topmostRectAt([background, foreground], { x: 200, y: 200 }), foreground)

  // Inside the frontmost window, its child control beats the window itself.
  const control: ZRect = { x: 300, y: 300, width: 80, height: 30, z: 0 }
  assert.deepEqual(topmostRectAt([foreground, control], { x: 310, y: 310 }), control)

  // Outside the covered area the next window still matches.
  assert.deepEqual(topmostRectAt([foreground, screen], { x: 1500, y: 900 }), foreground)
  assert.equal(topmostRectAt([screen], { x: -10, y: -10 }), null)
  assert.equal(topmostRectAt([], { x: 1, y: 1 }), null)
})

test('boundsAt uses the containing monitor, then the nearest one', () => {
  const monitors: Rect[] = [
    { x: 0, y: 0, width: 1920, height: 1080 },
    { x: 1920, y: 0, width: 1280, height: 1024 },
  ]
  assert.deepEqual(boundsAt(monitors, { x: 2500, y: 500 }), monitors[1])
  assert.deepEqual(boundsAt(monitors, { x: 1900, y: 500 }), monitors[0])
  // A gap between two stacked screens resolves deterministically.
  assert.deepEqual(boundsAt(monitors, { x: 4000, y: 900 }), monitors[1])
  assert.equal(boundsAt([], { x: 0, y: 0 }), null)
})

test('mosaic cells snap to a global grid and cover the rect', () => {
  const grid = mosaicGrid({ x: 13, y: 27, width: 40, height: 21 }, 10)
  assert.deepEqual(grid, { x: 10, y: 20, width: 50, height: 30 })
  assert.equal(grid.x % 10, 0)
  assert.equal(grid.y % 10, 0)
  assert.equal(grid.width % 10, 0)
  assert.equal(grid.height % 10, 0)
  // Two overlapping strokes inside one row produce identically aligned cells.
  assert.deepEqual(
    mosaicGrid({ x: 13, y: 27, width: 3, height: 3 }, 10),
    mosaicGrid({ x: 14, y: 28, width: 1, height: 1 }, 10),
  )
  // Tiny selections still get one whole cell.
  assert.deepEqual(mosaicGrid({ x: 3, y: 3, width: 1, height: 1 }, 10), {
    x: 0,
    y: 0,
    width: 10,
    height: 10,
  })
})

test('pixelCrop maps CSS pixels onto the bitmap and clamps edges', () => {
  const crop = pixelCrop({ x: 10, y: 20, width: 100, height: 50 }, 2, 2, 400, 300)
  assert.deepEqual(crop, { x: 20, y: 40, width: 200, height: 100 })

  const clamped = pixelCrop({ x: -20, y: -20, width: 300, height: 300 }, 2, 2, 400, 300)
  assert.deepEqual(clamped, { x: 0, y: 0, width: 400, height: 300 })

  const tiny = pixelCrop({ x: 399, y: 299, width: 1, height: 1 }, 1, 1, 400, 300)
  assert.deepEqual(tiny, { x: 399, y: 299, width: 1, height: 1 })
})

test('encodeCropRequest writes a little-endian header and the RGBA layer', () => {
  const crop = { x: 1, y: 2, width: 3, height: 4 }
  const plain = encodeCropRequest(crop, null)
  assert.equal(plain.length, CROP_HEADER_BYTES)
  const header = new DataView(plain.buffer)
  assert.equal(header.getUint32(0, true), 1)
  assert.equal(header.getUint32(4, true), 2)
  assert.equal(header.getUint32(8, true), 3)
  assert.equal(header.getUint32(12, true), 4)
  // Rust decodes with `u32::from_le_bytes`, so the first byte is the low byte.
  assert.deepEqual([...plain.slice(0, 4)], [1, 0, 0, 0])

  const layer = new Uint8Array(3 * 4 * 4).fill(0x7f)
  const withLayer = encodeCropRequest(crop, layer)
  assert.equal(withLayer.length, CROP_HEADER_BYTES + layer.length)
  assert.deepEqual([...withLayer.slice(0, CROP_HEADER_BYTES)], [...plain])
  assert.deepEqual([...withLayer.slice(CROP_HEADER_BYTES)], [...layer])
})

test('encodeCropRequest keeps 4K coordinates inside u32', () => {
  const request = encodeCropRequest({ x: 3840, y: 2160, width: 1, height: 1 }, null)
  const header = new DataView(request.buffer)
  assert.equal(header.getUint32(0, true), 3840)
  assert.equal(header.getUint32(4, true), 2160)
})
