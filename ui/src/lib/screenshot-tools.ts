/**
 * Geometry helpers for the desktop screenshot overlay.
 *
 * Everything here is pure and works in CSS pixels unless the name says
 * otherwise, so selection clamping against a monitor, handle hit-testing and
 * the mosaic grid can be unit tested without a DOM.
 */

export interface Point {
  x: number
  y: number
}

export interface Rect {
  x: number
  y: number
  width: number
  height: number
}

/** A monitor rectangle in the overlay's coordinate space. */
export type Bounds = Rect

export type Handle = 'nw' | 'n' | 'ne' | 'e' | 'se' | 's' | 'sw' | 'w'

/** Width of the drawn mosaic blocks, in CSS pixels. */
export const MOSAIC_BLOCK = 10
/** Smallest selection edge length the overlay keeps, in CSS pixels. */
export const MIN_SELECTION = 4

export function clamp(value: number, min: number, max: number): number {
  if (max < min) return min
  return Math.min(Math.max(value, min), max)
}

/** Axis-aligned rect spanned by two drag points, normalised for any drag direction. */
export function rectBetween(a: Point, b: Point): Rect {
  return {
    x: Math.min(a.x, b.x),
    y: Math.min(a.y, b.y),
    width: Math.abs(a.x - b.x),
    height: Math.abs(a.y - b.y),
  }
}

export function pointInRect(point: Point, rect: Rect, padding = 0): boolean {
  return (
    point.x >= rect.x - padding &&
    point.x <= rect.x + rect.width + padding &&
    point.y >= rect.y - padding &&
    point.y <= rect.y + rect.height + padding
  )
}

/** Which resize handle (if any) sits under the pointer. Corners win over edges. */
export function hitHandle(point: Point, rect: Rect, size = 9): Handle | null {
  const nearLeft = Math.abs(point.x - rect.x) <= size
  const nearRight = Math.abs(point.x - (rect.x + rect.width)) <= size
  const nearTop = Math.abs(point.y - rect.y) <= size
  const nearBottom = Math.abs(point.y - (rect.y + rect.height)) <= size
  const withinX = point.x >= rect.x - size && point.x <= rect.x + rect.width + size
  const withinY = point.y >= rect.y - size && point.y <= rect.y + rect.height + size

  if (nearLeft && nearTop) return 'nw'
  if (nearRight && nearTop) return 'ne'
  if (nearLeft && nearBottom) return 'sw'
  if (nearRight && nearBottom) return 'se'
  if (nearTop && withinX) return 'n'
  if (nearBottom && withinX) return 's'
  if (nearLeft && withinY) return 'w'
  if (nearRight && withinY) return 'e'
  return null
}

/** A rectangle carrying its window Z order; 0 is the frontmost window. */
export interface ZRect extends Rect {
  z: number
}

/**
 * Topmost rectangle containing the point, matching `WindowFromPoint` instead of
 * "smallest rectangle". The smallest `z` wins, so a window covered by a
 * full-screen one can never steal the hover; within the same window/`z` the
 * smallest area wins so child controls beat their parent.
 */
export function topmostRectAt(rects: ZRect[], point: Point): ZRect | null {
  let best: ZRect | null = null
  let bestArea = Number.POSITIVE_INFINITY
  for (const rect of rects) {
    if (!pointInRect(point, rect)) continue
    const area = rect.width * rect.height
    if (best === null || rect.z < best.z || (rect.z === best.z && area < bestArea)) {
      best = rect
      bestArea = area
    }
  }
  return best
}

/** Monitor containing the point, or the closest one when the point is in a gap. */
export function boundsAt(monitors: Bounds[], point: Point): Bounds | null {
  if (monitors.length === 0) return null
  const containing = monitors.find((bounds) => {
    return (
      point.x >= bounds.x &&
      point.x <= bounds.x + bounds.width &&
      point.y >= bounds.y &&
      point.y <= bounds.y + bounds.height
    )
  })
  if (containing) return containing

  let best = monitors[0]
  let bestDistance = Number.POSITIVE_INFINITY
  for (const bounds of monitors) {
    const dx = point.x - clamp(point.x, bounds.x, bounds.x + bounds.width)
    const dy = point.y - clamp(point.y, bounds.y, bounds.y + bounds.height)
    const distance = dx * dx + dy * dy
    if (distance < bestDistance) {
      best = bounds
      bestDistance = distance
    }
  }
  return best
}

function clampPoint(point: Point, bounds: Bounds): Point {
  return {
    x: clamp(point.x, bounds.x, bounds.x + bounds.width),
    y: clamp(point.y, bounds.y, bounds.y + bounds.height),
  }
}

/** Selection for a drag. The active monitor is the one the drag started on. */
export function selectionFromDrag(anchor: Point, current: Point, bounds: Bounds): Rect {
  return rectBetween(clampPoint(anchor, bounds), clampPoint(current, bounds))
}

export function moveRect(base: Rect, dx: number, dy: number, bounds: Bounds): Rect {
  const width = Math.min(base.width, bounds.width)
  const height = Math.min(base.height, bounds.height)
  return {
    x: clamp(base.x + dx, bounds.x, bounds.x + bounds.width - width),
    y: clamp(base.y + dy, bounds.y, bounds.y + bounds.height - height),
    width,
    height,
  }
}

/** Drag one handle; the opposite edges stay put and the rect never leaves `bounds`. */
export function resizeRect(
  base: Rect,
  handle: Handle,
  dx: number,
  dy: number,
  bounds: Bounds,
  minSize = 8,
): Rect {
  const min = Math.min(minSize, Math.min(bounds.width, bounds.height))
  let left = base.x
  let top = base.y
  let right = base.x + base.width
  let bottom = base.y + base.height

  const maxLeft = right - min
  const maxTop = bottom - min

  if (handle.includes('w')) left = clamp(left + dx, bounds.x, maxLeft)
  if (handle.includes('e')) right = clamp(right + dx, left + min, bounds.x + bounds.width)
  if (handle.includes('n')) top = clamp(top + dy, bounds.y, maxTop)
  if (handle.includes('s')) bottom = clamp(bottom + dy, top + min, bounds.y + bounds.height)

  return { x: left, y: top, width: right - left, height: bottom - top }
}

/** Expand a rect to whole mosaic cells so repeated strokes line up. */
export function mosaicGrid(rect: Rect, block = MOSAIC_BLOCK): Rect {
  const cell = Math.max(1, Math.round(block))
  const x = Math.floor(rect.x / cell) * cell
  const y = Math.floor(rect.y / cell) * cell
  const right = Math.ceil((rect.x + rect.width) / cell) * cell
  const bottom = Math.ceil((rect.y + rect.height) / cell) * cell
  return { x, y, width: Math.max(cell, right - x), height: Math.max(cell, bottom - y) }
}

/** Selection in source-image pixels, clamped to the bitmap for `drawImage`. */
export function pixelCrop(
  rect: Rect,
  scaleX: number,
  scaleY: number,
  maxWidth: number,
  maxHeight: number,
): Rect {
  const left = clamp(Math.round(rect.x * scaleX), 0, Math.max(0, maxWidth - 1))
  const top = clamp(Math.round(rect.y * scaleY), 0, Math.max(0, maxHeight - 1))
  const right = clamp(Math.round((rect.x + rect.width) * scaleX), left + 1, maxWidth)
  const bottom = clamp(Math.round((rect.y + rect.height) * scaleY), top + 1, maxHeight)
  return { x: left, y: top, width: right - left, height: bottom - top }
}

/**
 * Bytes in the confirm / save request header: `x`, `y`, `width`, `height` as
 * little-endian u32. Rust reads them with `u32::from_le_bytes`, so the layout
 * is platform independent.
 */
export const CROP_HEADER_BYTES = 16

/**
 * Encode the confirm / save request: the crop rectangle in the frozen frame's
 * physical pixels, then the annotation layer's raw RGBA (or nothing when the
 * crop has no annotations). Rust crops the BMP it already holds, so the 33MB
 * frame never travels back through the IPC boundary and no PNG is encoded here.
 */
export function encodeCropRequest(
  crop: Rect,
  overlay: Uint8Array | null,
): Uint8Array {
  const bytes = overlay?.length ?? 0
  const request = new Uint8Array(CROP_HEADER_BYTES + bytes)
  const header = new DataView(request.buffer, 0, CROP_HEADER_BYTES)
  header.setUint32(0, crop.x, true)
  header.setUint32(4, crop.y, true)
  header.setUint32(8, crop.width, true)
  header.setUint32(12, crop.height, true)
  if (overlay) request.set(overlay, CROP_HEADER_BYTES)
  return request
}
