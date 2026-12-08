/**
 * Frame-by-frame "drain" for streaming text, copied from ai-mate's
 * `stream-text-drain.ts`. The backend sends a batch of characters at once;
 * replacing the line with the whole batch makes it jump. This spreads the
 * burst over a few frames and shows the newest characters as they arrive.
 */
import { useEffect, useLayoutEffect, useRef, useState } from "react";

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

type DrainState = { source: string; shown: number };

/**
 * Reveal a streaming string frame by frame.
 *
 * A growing source keeps its position: only the new tail is drained. A
 * different source (a new line, step or row) restarts from the beginning so a
 * line never appears with a chunk of unrelated text already filled in.
 */
export function useDrainedText(
  full: string,
  streaming: boolean,
  options: DrainOptions = {},
): string {
  // A streaming mount often already holds the first backend batch. Starting
  // at `full.length` would paint that burst in one frame — the jump this
  // hook exists to hide. Settled text still opens at its full length.
  const [state, setState] = useState<DrainState>({
    source: full,
    shown: streaming ? 0 : full.length,
  });
  const { catchUpFrames, maxStepPerFrame, snapThreshold, mode } = options;

  if (state.source !== full) {
    // Adjusting state during render is React's documented pattern for deriving
    // from props; it re-renders before anything reaches the screen.
    setState(
      full.startsWith(state.source)
        ? { source: full, shown: Math.min(state.shown, full.length) }
        : { source: full, shown: 0 },
    );
  }
  const shown = state.source === full ? Math.min(state.shown, full.length) : 0;

  useEffect(() => {
    if (!streaming || shown >= full.length) return;
    const frame = requestAnimationFrame(() => {
      setState((current) =>
        current.source === full
          ? {
              source: full,
              shown: nextDrainLength(full, current.shown, {
                catchUpFrames,
                maxStepPerFrame,
                snapThreshold,
                mode,
              }),
            }
          : current,
      );
    });
    return () => cancelAnimationFrame(frame);
  }, [full, streaming, shown, catchUpFrames, maxStepPerFrame, snapThreshold, mode]);

  return streaming ? full.slice(0, shown) : full;
}

/**
 * Keep a single-line container scrolled to its newest characters and report
 * whether it currently overflows. The dependency is the drained text, so the
 * tail follows every frame.
 */
export function useTailFollow<T extends HTMLElement>(text: string) {
  const ref = useRef<T>(null);
  const [overflowing, setOverflowing] = useState(false);

  useLayoutEffect(() => {
    const node = ref.current;
    if (!node) return;
    node.scrollLeft = node.scrollWidth;
    const next = node.scrollWidth > node.clientWidth + 1;
    setOverflowing((current) => (current === next ? current : next));
  }, [text]);

  return { ref, overflowing };
}
