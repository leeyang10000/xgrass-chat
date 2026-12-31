/** Overlay rail used on the main-agent chat page below this width. */
export const TASK_SIDEBAR_OVERLAY_MQ = "(max-width: 820px)";
/** Left-edge strip that starts an open swipe. */
export const TASK_SIDEBAR_EDGE_PX = 28;
/** Horizontal lead before the gesture locks (and vertical scroll is ignored). */
export const TASK_SIDEBAR_LOCK_PX = 8;
const SETTLE_VELOCITY_PX_S = 700;

export function clamp01(value: number): number {
  if (!Number.isFinite(value)) return 0;
  return Math.min(1, Math.max(0, value));
}

/** Progress 0..1 from an in-flight horizontal drag. */
export function sidebarProgressFromDrag(
  open: boolean,
  deltaX: number,
  width: number,
): number {
  if (!(width > 0) || !Number.isFinite(deltaX)) return open ? 1 : 0;
  return clamp01((open ? 1 : 0) + deltaX / width);
}

/** Snap open when flung right, closed when flung left, else by midpoint. */
export function sidebarShouldOpen(progress: number, velocityX: number): boolean {
  if (Math.abs(velocityX) >= SETTLE_VELOCITY_PX_S) return velocityX > 0;
  return clamp01(progress) >= 0.5;
}

export function sidebarOverlayActive(
  media: Pick<MediaQueryList, "matches"> | null | undefined = undefined,
): boolean {
  if (media) return media.matches;
  if (typeof window === "undefined" || typeof window.matchMedia !== "function") {
    return false;
  }
  return window.matchMedia(TASK_SIDEBAR_OVERLAY_MQ).matches;
}

export function sidebarSwipeMayStart(
  open: boolean,
  clientX: number,
  edgePx = TASK_SIDEBAR_EDGE_PX,
): boolean {
  if (open) return true;
  return Number.isFinite(clientX) && clientX <= edgePx;
}

export function isSidebarSwipeIgnoreTarget(target: EventTarget | null): boolean {
  if (typeof Element === "undefined" || !(target instanceof Element)) return false;
  return Boolean(
    target.closest(
      "input, textarea, select, [contenteditable='true'], .task-sidebar-resizer, .task-sidebar-search",
    ),
  );
}
