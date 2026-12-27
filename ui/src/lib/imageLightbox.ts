/**
 * Layout size for the chat image lightbox.
 *
 * Zoom must change the element's CSS width/height. Scaling a already-fitted
 * `<img>` with `transform: scale()` only enlarges the downsampled compositor
 * layer, so 720p and 4K both look soft. Sizing from the source bitmap lets
 * the engine resample from the original pixels up to native resolution.
 *
 * `zoom = 1` is "contain in the stage, never upscale".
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
