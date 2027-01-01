/**
 * Layout and wheel/pinch math for the chat image lightbox.
 *
 * The visible zoom is a GPU `transform: scale` on a source-sized bitmap so
 * trackpad motion stays continuous. `zoom = 1` is "contain in the stage,
 * never upscale". Layout width/height stay at that fit box so wheel events
 * do not reflow and re-decode the image on every tick.
 */

export const MIN_ZOOM = 0.1;
export const MAX_ZOOM = 16;
/** Pixel-delta sensitivity for mouse / two-finger scroll. */
export const WHEEL_PIXEL_GAIN = 0.002;
/**
 * Chromium maps a trackpad pinch to `wheel` + `ctrlKey` with small pixel
 * deltas. A higher gain makes that path match finger span instead of needing
 * many pinches to cover the zoom range.
 */
export const PINCH_WHEEL_GAIN = 0.01;

export type ImageView = { zoom: number; x: number; y: number };

export function clampZoom(value: number, min = MIN_ZOOM, max = MAX_ZOOM): number {
  if (!Number.isFinite(value)) return 1;
  return Math.min(max, Math.max(min, value));
}

/**
 * Map a wheel event to the next zoom. Pixel deltas (trackpads, pinch) scale
 * continuously with `deltaY`; line/page notches stay proportional so a mouse
 * wheel is not a flat 15% jump on every event.
 *
 * `ctrlKey` is the Chromium pinch-to-zoom signal and uses a higher gain so
 * one pinch can cover a useful range. Safari/WKWebView pinches should go
 * through `zoomFromPinchRatio` instead (1:1 finger span).
 */
export function zoomFromWheelDelta(
  zoom: number,
  deltaY: number,
  deltaMode = 0,
  ctrlKey = false,
): number {
  let dy = deltaY;
  if (deltaMode === 1) dy *= 16;
  else if (deltaMode === 2) dy *= 800;
  const gain = ctrlKey && deltaMode === 0 ? PINCH_WHEEL_GAIN : WHEEL_PIXEL_GAIN;
  return clampZoom(zoom * Math.exp(-dy * gain));
}

/** Live pinch: `base * (currentSpan / startSpan)`, matching finger distance. */
export function zoomFromPinchRatio(base: number, ratio: number): number {
  if (!Number.isFinite(base) || !Number.isFinite(ratio) || ratio <= 0) {
    return clampZoom(base);
  }
  return clampZoom(base * ratio);
}

/**
 * Keep the point under the cursor / fingers still while zoom changes.
 * `offsetX` / `offsetY` are relative to the stage centre.
 */
export function zoomAroundPoint(
  view: ImageView,
  nextZoom: number,
  offsetX: number,
  offsetY: number,
): ImageView {
  const zoom = clampZoom(nextZoom);
  if (zoom === view.zoom) return view.zoom === zoom ? view : { ...view, zoom };
  const ratio = zoom / view.zoom;
  return {
    zoom,
    x: view.x + (1 - ratio) * (offsetX - view.x),
    y: view.y + (1 - ratio) * (offsetY - view.y),
  };
}

export function pointerSpan(
  a: { x: number; y: number },
  b: { x: number; y: number },
): number {
  return Math.hypot(b.x - a.x, b.y - a.y);
}

export function pointerCentroid(
  a: { x: number; y: number },
  b: { x: number; y: number },
): { x: number; y: number } {
  return { x: (a.x + b.x) / 2, y: (a.y + b.y) / 2 };
}

/** CSS-pixel size of the source so 1 device pixel maps to 1 image pixel. */
export function cssPixelSize(
  naturalWidth: number,
  naturalHeight: number,
  devicePixelRatio: number,
): { width: number; height: number } | null {
  const dpr = devicePixelRatio > 0 ? devicePixelRatio : 1;
  if (naturalWidth <= 0 || naturalHeight <= 0) return null;
  return { width: naturalWidth / dpr, height: naturalHeight / dpr };
}

/**
 * Fit-box of the image in the stage. `zoom` is kept for callers that want the
 * settled pixel size; the live lightbox passes 1 so layout stays still.
 */
export function fittedImageSize(
  naturalWidth: number,
  naturalHeight: number,
  availWidth: number,
  availHeight: number,
  zoom: number,
): { width: number; height: number } | null {
  if (
    naturalWidth <= 0 ||
    naturalHeight <= 0 ||
    availWidth <= 0 ||
    availHeight <= 0 ||
    !Number.isFinite(zoom) ||
    zoom <= 0
  ) {
    return null;
  }
  const fit = Math.min(availWidth / naturalWidth, availHeight / naturalHeight, 1);
  const width = Math.max(1, Math.round(naturalWidth * fit * zoom));
  const height = Math.max(1, Math.round((width * naturalHeight) / naturalWidth));
  return { width, height };
}

/** Content box of a padded stage, in CSS pixels. */
export function stageContentSize(element: HTMLElement): { width: number; height: number } {
  const style = getComputedStyle(element);
  const width =
    element.clientWidth -
    parseFloat(style.paddingLeft || "0") -
    parseFloat(style.paddingRight || "0");
  const height =
    element.clientHeight -
    parseFloat(style.paddingTop || "0") -
    parseFloat(style.paddingBottom || "0");
  return { width: Math.max(0, width), height: Math.max(0, height) };
}
