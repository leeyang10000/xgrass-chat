export type QuoteBarSide = "above" | "below";

export const QUOTE_BAR_GAP = 8;
export const QUOTE_BAR_MARGIN = 8;
/** Ignore sub-pixel / selection-handle jitter so the pill does not chase the range. */
export const QUOTE_BAR_MOVE_PX = 4;
/** Stay on the current side unless it is clipped by more than this. */
export const QUOTE_BAR_FLIP_SLACK = 16;

export interface QuoteBarAnchor {
  left: number;
  right: number;
  top: number;
  bottom: number;
}

export interface QuoteBarPos {
  left: number;
  top: number;
}

export function quoteBarPlacement(input: {
  anchor: QuoteBarAnchor;
  barWidth: number;
  barHeight: number;
  viewportWidth: number;
  viewportHeight: number;
  side: QuoteBarSide;
}): { pos: QuoteBarPos; side: QuoteBarSide } {
  const { barWidth: width, barHeight: height, viewportWidth, viewportHeight } = input;
  const center =
    (Math.max(input.anchor.left, 0) + Math.min(input.anchor.right, viewportWidth)) / 2;
  const left = Math.round(
    Math.max(
      QUOTE_BAR_MARGIN,
      Math.min(center - width / 2, viewportWidth - width - QUOTE_BAR_MARGIN),
    ),
  );
  const above = input.anchor.top - height - QUOTE_BAR_GAP;
  const below = input.anchor.bottom + QUOTE_BAR_GAP;
  const fitsAbove = above >= QUOTE_BAR_MARGIN;
  const fitsBelow = below + height <= viewportHeight - QUOTE_BAR_MARGIN;
  let side = input.side;
  if (side === "above") {
    if (above < QUOTE_BAR_MARGIN - QUOTE_BAR_FLIP_SLACK && fitsBelow) side = "below";
  } else if (fitsAbove && (above >= QUOTE_BAR_MARGIN || !fitsBelow)) {
    side = "above";
  }
  const rawTop = side === "above" ? above : below;
  const top = Math.round(
    Math.max(
      QUOTE_BAR_MARGIN,
      Math.min(rawTop, viewportHeight - height - QUOTE_BAR_MARGIN),
    ),
  );
  return { pos: { left, top }, side };
}

export function quoteBarMoved(
  from: QuoteBarPos | null,
  to: QuoteBarPos,
  threshold = QUOTE_BAR_MOVE_PX,
): boolean {
  if (from === null) return true;
  return Math.abs(from.left - to.left) >= threshold || Math.abs(from.top - to.top) >= threshold;
}

export function sameQuoteSelection(
  current: { source: unknown; text: string } | null,
  next: { source: unknown; text: string },
): boolean {
  return current !== null && current.source === next.source && current.text === next.text;
}
