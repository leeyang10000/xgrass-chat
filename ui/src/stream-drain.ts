/**
 * Frame-by-frame "drain" for streaming text, copied from ai-mate's
 * `stream-text-drain.ts`. The backend sends a batch of characters at once;
 * replacing the line with the whole batch makes it jump. This spreads the
 * burst over a few frames and shows the newest characters as they arrive.
 */
import { useLayoutEffect, useRef, useState } from "react";

/**
 * `catchup` drains the backlog in a handful of frames so a collapsed preview
 * reaches the newest text quickly. `pace` instead reveals the buffer at a
 * steady rate, so batched deltas keep the body growing continuously instead of
 * finishing each batch and waiting for the next one.
 */
export type DrainMode = "catchup" | "pace";

export type DrainOptions = {
  catchUpFrames?: number;
  maxStepPerFrame?: number;
  snapThreshold?: number;
  mode?: DrainMode;
};

const DEFAULT_CATCH_UP_FRAMES = 6;
const DEFAULT_MAX_STEP_PER_FRAME = 48;
const DEFAULT_SNAP_THRESHOLD = 1500;
const DEFAULT_MODE: DrainMode = "catchup";

/** How many characters `pace` reveals per frame for a given backlog. */
function pacedStep(remaining: number): number {
  if (remaining > 240) return 8;
  if (remaining > 80) return 4;
  if (remaining > 24) return 2;
  return 1;
}

/** The prefix length (`[0, full.length]`, never below `shown`) to show next. */
export function nextDrainLength(
  full: string,
  shown: number,
  options: DrainOptions = {},
): number {
  const total = full.length;
  const catchUpFrames = Math.max(1, options.catchUpFrames ?? DEFAULT_CATCH_UP_FRAMES);
  const maxStep = Math.max(1, options.maxStepPerFrame ?? DEFAULT_MAX_STEP_PER_FRAME);
  const snapThreshold = Math.max(1, options.snapThreshold ?? DEFAULT_SNAP_THRESHOLD);
  const mode = options.mode ?? DEFAULT_MODE;

  const current = Math.min(Math.max(shown, 0), total);
  const remaining = total - current;
  if (remaining <= 0) return total;
  if (remaining >= snapThreshold) return total;

  const step =
    mode === "pace"
      ? pacedStep(remaining)
      : Math.min(maxStep, Math.max(1, Math.ceil(remaining / catchUpFrames)));
  return atCodePointBoundary(full, current + step);
}

/** Never split a UTF-16 surrogate pair (emoji and friends) across two frames. */
function atCodePointBoundary(full: string, next: number): number {
  if (next >= full.length) return full.length;
  const code = full.charCodeAt(next - 1);
  if (code >= 0xd800 && code <= 0xdbff) return next + 1;
  return next;
}

const FRAME_MS = 1000 / 60;

/** Carry fractional frames on fast displays and bound catch-up after a stall. */
export function drainFrame(full: string, shown: number, elapsed: number, options: DrainOptions) {
  const frames = Math.floor(elapsed / FRAME_MS + 1e-6);
  for (let i = 0; i < Math.min(frames, 3) && shown < full.length; i++) {
    shown = nextDrainLength(full, shown, options);
  }
  return { shown, remainder: Math.max(0, elapsed - frames * FRAME_MS) };
}

export function useDrainedText(
  full: string,
  streaming: boolean,
  options: DrainOptions = {},
): string {
  const [text, setText] = useState(streaming ? "" : full);
  const cursor = useRef({ full, shown: text.length });
  const { catchUpFrames, maxStepPerFrame, snapThreshold, mode } = options;
  const pending = streaming && text !== full;

  // Incoming deltas must not cancel the pending frame, even if they arrive
  // faster than the display refreshes.
  useLayoutEffect(() => {
    const previous = cursor.current;
    const shown = full.startsWith(previous.full) ? previous.shown : 0;
    cursor.current = { full, shown: pending ? shown : full.length };
  }, [full, pending]);

  useLayoutEffect(() => {
    if (!pending) return;
    const motion = window.matchMedia("(prefers-reduced-motion: reduce)");
    const settings = { catchUpFrames, maxStepPerFrame, snapThreshold, mode };
    let previous: number | undefined;
    let remainder = 0;
    const tick = (now: number) => {
      const current = cursor.current;
      const elapsed = previous === undefined ? FRAME_MS : remainder + now - previous;
      previous = now;
      const next = drainFrame(current.full, current.shown, elapsed, settings);
      remainder = next.remainder;
      if (next.shown !== current.shown || motion.matches || current.shown === current.full.length) {
        current.shown = motion.matches ? current.full.length : next.shown;
        setText(current.full.slice(0, current.shown));
      }
      frame = requestAnimationFrame(tick);
    };
    let frame = requestAnimationFrame(tick);
    return () => cancelAnimationFrame(frame);
  }, [pending, catchUpFrames, maxStepPerFrame, snapThreshold, mode]);

  if (!streaming) return full;
  return full.startsWith(text) ? text : full.slice(0, nextDrainLength(full, 0, options));
}

/** Observe both widths after layout instead of forcing layout on every character. */
export function useTailFollow() {
  const ref = useRef<HTMLSpanElement>(null);
  useLayoutEffect(() => {
    const viewport = ref.current;
    const line = viewport?.firstElementChild;
    if (!viewport || !line) return;
    let width = 0;
    let content = 0;
    let offset = 0;
    const observer = new ResizeObserver((entries) => {
      const previousWidth = width;
      for (const entry of entries) {
        if (entry.target === viewport) width = entry.contentRect.width;
        else content = entry.contentRect.width;
      }
      const next = Math.min(0, width - content);
      if (next === offset) return;
      // Reopening a hidden row or resizing a pane should not replay its history.
      const follow = width === previousWidth && next < offset && offset - next < width;
      viewport.toggleAttribute("data-follow", follow);
      viewport.toggleAttribute("data-overflow", next < 0);
      viewport.style.setProperty("--tail-offset", `${next}px`);
      offset = next;
    });
    observer.observe(viewport);
    observer.observe(line);
    return () => observer.disconnect();
  }, []);
  return ref;
}
