import { useCallback, useEffect, useLayoutEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { useLocale } from "../lib/locale";
import {
  quoteBarMoved,
  quoteBarPlacement,
  sameQuoteSelection,
  type QuoteBarSide,
} from "../lib/quoteBar.ts";
import { ingestTaskQuote } from "../lib/taskQuoteSink";

/**
 * Slim DOM selection helper: only a range wholly inside one settled
 * `[data-text-interaction-source]` is admitted. It is document-wide so text in
 * portaled overlays (TaskPreview) is quote-capable too; quotes taken inside a
 * task card go to that overlay composer, not the main-agent draft. The floating pill stays
 * above the first selected line and keeps the highlight alive via preventDefault.
 */

const EXCLUDED_ANCESTOR_SELECTOR =
  "[hidden], [inert], [data-text-interaction-exclude], .composer-wrap, [data-selection-action-bar], .turn-process, .turn-process-sticky";

const PROJECTED_BLOCK_TAGS = new Set([
  "ADDRESS", "ARTICLE", "ASIDE", "BLOCKQUOTE", "DD", "DIV", "DL", "DT",
  "FIGCAPTION", "FIGURE", "FOOTER", "H1", "H2", "H3", "H4", "H5", "H6",
  "HEADER", "LI", "MAIN", "NAV", "OL", "P", "PRE", "SECTION", "TABLE",
  "TBODY", "TFOOT", "THEAD", "TR", "UL",
]);
const PROJECTED_CELL_TAGS = new Set(["TD", "TH"]);

function excluded(element: Element): boolean {
  if (
    element.matches(
      ".katex-mathml, [data-text-interaction-exclude], [hidden], .sr-only, .composer-wrap, [data-selection-action-bar]",
    )
  ) {
    return true;
  }
  if (
    element.matches('[aria-hidden="true"]') &&
    !element.matches(".katex-html")
  ) {
    return true;
  }
  return element.tagName === "BUTTON" && element.parentElement?.tagName !== "CODE";
}

function projectedBoundary(node: Node): "\n" | "\t" | "" {
  const tag = (node as Element).tagName;
  if (PROJECTED_CELL_TAGS.has(tag)) return "\t";
  return PROJECTED_BLOCK_TAGS.has(tag) ? "\n" : "";
}

function projectedSeparator(previous: Node, current: Node): "\n" | "\t" | "" {
  const left = projectedBoundary(previous);
  const right = projectedBoundary(current);
  if (left === "\n" || right === "\n") return "\n";
  return left === "\t" || right === "\t" ? "\t" : "";
}

interface ProjectedText {
  text: string;
  offsets: number[];
}

function projectedText(node: Text): ProjectedText {
  const source = node.data;
  const parent = node.parentElement;
  const view = node.ownerDocument.defaultView;
  const whiteSpace =
    parent === null || view === null ? "" : view.getComputedStyle(parent).whiteSpace;
  const preservesBreaks =
    whiteSpace === "pre" ||
    whiteSpace === "pre-wrap" ||
    whiteSpace === "pre-line" ||
    whiteSpace === "break-spaces";
  const offsets = new Array<number>(source.length + 1).fill(0);
  const structuralWhitespace =
    !preservesBreaks &&
    /^[\t\n\f\r ]*$/u.test(source) &&
    [node.previousSibling, node.nextSibling].some(
      (sibling) => sibling !== null && projectedBoundary(sibling) !== "",
    );
  if (structuralWhitespace) return { text: "", offsets };
  let text = "";
  let cursor = 0;
  if (
    !preservesBreaks &&
    (node.previousSibling as Element | null)?.tagName === "BR" &&
    source.startsWith("\n")
  ) {
    cursor = 1;
  }
  while (cursor < source.length) {
    const softBreak = preservesBreaks
      ? null
      : /^[ \t]*[\r\n]+[ \t]*/u.exec(source.slice(cursor));
    if (softBreak !== null) {
      const end = cursor + softBreak[0].length;
      for (let index = cursor; index < end; index += 1) offsets[index] = text.length;
      text += " ";
      offsets[end] = text.length;
      cursor = end;
      continue;
    }
    offsets[cursor] = text.length;
    text += source.charAt(cursor);
    cursor += 1;
    offsets[cursor] = text.length;
  }
  return { text, offsets };
}

interface ProjectedTextSpan {
  node: Text;
  start: number;
  offsets: number[];
}

interface ProjectedFragment {
  text: string;
  spans: ProjectedTextSpan[];
  boundaries: Array<[Node, number[]]>;
}

function projectedFragment(node: Node): ProjectedFragment {
  if (node.nodeType === Node.TEXT_NODE) {
    const projected = projectedText(node as Text);
    return {
      text: projected.text,
      spans:
        projected.offsets.length <= 1
          ? []
          : [{ node: node as Text, start: 0, offsets: projected.offsets }],
      boundaries: [],
    };
  }
  if (node.nodeType !== Node.ELEMENT_NODE) {
    return { text: "", spans: [], boundaries: [] };
  }
  const element = node as Element;
  if (excluded(element)) return { text: "", spans: [], boundaries: [] };
  if (element.tagName === "BR") return { text: "\n", spans: [], boundaries: [] };
  let text = "";
  let previous: Node | null = null;
  const spans: ProjectedTextSpan[] = [];
  const boundaries: Array<[Node, number[]]> = [];
  const offsets = new Array<number>(node.childNodes.length + 1).fill(0);
  for (const [index, child] of [...node.childNodes].entries()) {
    const fragment = projectedFragment(child);
    if (fragment.text !== "" && previous !== null) {
      const separator = projectedSeparator(previous, child);
      const needsSeparator =
        separator === "\n"
          ? !text.endsWith("\n") && !fragment.text.startsWith("\n")
          : separator === "\t" &&
            !/[\t\n]$/u.test(text) &&
            !/^[\t\n]/u.test(fragment.text);
      if (needsSeparator) text += separator;
    }
    offsets[index] = text.length;
    const base = text.length;
    text += fragment.text;
    for (const span of fragment.spans) {
      spans.push({ node: span.node, start: base + span.start, offsets: span.offsets });
    }
    for (const [owner, childOffsets] of fragment.boundaries) {
      boundaries.push([owner, childOffsets.map((offset) => base + offset)]);
    }
    if (fragment.text !== "") previous = child;
    offsets[index + 1] = text.length;
  }
  boundaries.push([node, offsets]);
  return { text, spans, boundaries };
}

function projectedOffset(
  projection: ProjectedFragment,
  container: Node,
  offset: number,
): number | null {
  if (container.nodeType === Node.TEXT_NODE) {
    const span = projection.spans.find((candidate) => candidate.node === container);
    const projected = span?.offsets[offset];
    return span === undefined || projected === undefined
      ? null
      : span.start + projected;
  }
  const boundaries = projection.boundaries.find(([owner]) => owner === container)?.[1];
  return boundaries?.[offset] ?? null;
}

function sourceOf(node: Node): HTMLElement | null {
  const element = node as Partial<Element>;
  if (element.closest) {
    const source = element.closest<HTMLElement>("[data-text-interaction-source]");
    if (source) return source;
  }
  return node.parentElement?.closest<HTMLElement>("[data-text-interaction-source]") ?? null;
}

function admittedSource(node: Node): HTMLElement | null {
  const source = sourceOf(node);
  if (source === null || source.closest(EXCLUDED_ANCESTOR_SELECTOR) !== null) {
    return null;
  }
  return source;
}

function nodeInSource(source: HTMLElement, node: Node): boolean {
  return node === source || source.contains(node);
}

/** Double/triple-click often lands the caret in chrome (quote mark, next fold). */
function sourceForRange(range: Range): HTMLElement | null {
  const startSource = admittedSource(range.startContainer);
  if (startSource) return startSource;
  const endSource = admittedSource(range.endContainer);
  if (endSource) return endSource;
  const ancestor =
    range.commonAncestorContainer.nodeType === Node.ELEMENT_NODE
      ? (range.commonAncestorContainer as Element)
      : range.commonAncestorContainer.parentElement;
  if (ancestor === null) return null;
  if (
    ancestor instanceof HTMLElement &&
    ancestor.matches("[data-text-interaction-source]") &&
    ancestor.closest(EXCLUDED_ANCESTOR_SELECTOR) === null
  ) {
    return ancestor;
  }
  for (const source of ancestor.querySelectorAll<HTMLElement>(
    "[data-text-interaction-source]",
  )) {
    if (source.closest(EXCLUDED_ANCESTOR_SELECTOR) !== null) continue;
    try {
      if (range.intersectsNode(source)) return source;
    } catch {
      continue;
    }
  }
  return null;
}

function clampRangeToSource(range: Range, source: HTMLElement): Range | null {
  if (nodeInSource(source, range.startContainer) && nodeInSource(source, range.endContainer)) {
    return range.collapsed ? null : range.cloneRange();
  }
  try {
    if (!range.intersectsNode(source)) return null;
  } catch {
    return null;
  }
  const next = range.cloneRange();
  const bounds = source.ownerDocument.createRange();
  bounds.selectNodeContents(source);
  try {
    if (
      !nodeInSource(source, next.startContainer) ||
      next.compareBoundaryPoints(Range.START_TO_START, bounds) < 0
    ) {
      next.setStart(bounds.startContainer, bounds.startOffset);
    }
    if (
      !nodeInSource(source, next.endContainer) ||
      next.compareBoundaryPoints(Range.END_TO_END, bounds) > 0
    ) {
      next.setEnd(bounds.endContainer, bounds.endOffset);
    }
  } catch {
    next.setStart(bounds.startContainer, bounds.startOffset);
    next.setEnd(bounds.endContainer, bounds.endOffset);
  }
  return next.collapsed ? null : next;
}

function selectionCoversSource(source: HTMLElement): boolean {
  const selection = source.ownerDocument.getSelection();
  if (selection === null || selection.rangeCount !== 1 || selection.isCollapsed) {
    return false;
  }
  try {
    return selection.getRangeAt(0).intersectsNode(source);
  } catch {
    return selection.toString().trim() !== "";
  }
}

interface ActiveSelection {
  source: HTMLElement;
  range: Range;
  text: string;
}

function readTextSelection(
  root: HTMLElement,
  selection: Selection | null,
): ActiveSelection | null {
  if (selection === null || selection.rangeCount !== 1 || selection.isCollapsed) {
    return null;
  }
  try {
    const selected = selection.getRangeAt(0);
    const source = sourceForRange(selected);
    if (source === null || !root.contains(source)) return null;
    // Double-click / CJK select-all often overshoots into the next fold bar.
    // Keep the overlapping quoteable text instead of dropping the whole range.
    const range = clampRangeToSource(selected, source);
    if (range === null) return null;
    const projection = projectedFragment(source);
    const start = projectedOffset(projection, range.startContainer, range.startOffset);
    const end = projectedOffset(projection, range.endContainer, range.endOffset);
    if (start === null || end === null) {
      const text = projection.text.trim();
      return text === "" ? null : { source, range, text };
    }
    const from = Math.min(start, end);
    const to = Math.max(start, end);
    const text = projection.text.slice(from, to).trim();
    if (text === "") return null;
    return { source, range, text };
  } catch {
    return null;
  }
}

interface Bounds {
  left: number;
  right: number;
  top: number;
  bottom: number;
}

function clientBounds(rect: DOMRect): Bounds | undefined {
  return rect.width > 0 && rect.height > 0
    ? { left: rect.left, right: rect.right, top: rect.top, bottom: rect.bottom }
    : undefined;
}

function firstLineBounds(range: Range, fallback?: HTMLElement): Bounds | undefined {
  const rects = [...range.getClientRects()].filter(
    (rect) => rect.width > 0 && rect.height > 0,
  );
  if (rects.length === 0) {
    return (
      clientBounds(range.getBoundingClientRect()) ??
      (fallback ? clientBounds(fallback.getBoundingClientRect()) : undefined)
    );
  }
  const first = rects[0];
  const line: Bounds = {
    left: first.left,
    right: first.right,
    top: first.top,
    bottom: first.bottom,
  };
  for (const rect of rects.slice(1)) {
    const overlap =
      Math.min(rect.bottom, first.bottom) - Math.max(rect.top, first.top);
    if (overlap * 2 <= Math.max(rect.height, first.height)) continue;
    line.left = Math.min(line.left, rect.left);
    line.right = Math.max(line.right, rect.right);
    line.top = Math.min(line.top, rect.top);
    line.bottom = Math.max(line.bottom, rect.bottom);
  }
  return line;
}

export function QuoteSelection({
  onQuote,
}: {
  onQuote: (text: string) => void;
}) {
  const { t } = useLocale();
  const [active, setActive] = useState<ActiveSelection | null>(null);
  const [pos, setPos] = useState<{ left: number; top: number } | null>(null);
  const [armed, setArmed] = useState(false);
  const surfaceRef = useRef<HTMLDivElement>(null);
  const activeRef = useRef<ActiveSelection | null>(null);
  const posRef = useRef<{ left: number; top: number } | null>(null);
  const sideRef = useRef<QuoteBarSide>("above");
  const onQuoteRef = useRef(onQuote);
  const dismissTimerRef = useRef<number | undefined>(undefined);
  onQuoteRef.current = onQuote;

  const updatePos = useCallback((next: { left: number; top: number } | null) => {
    posRef.current = next;
    setPos((current) => {
      if (current === null && next === null) return current;
      if (
        current !== null &&
        next !== null &&
        current.left === next.left &&
        current.top === next.top
      ) {
        return current;
      }
      return next;
    });
  }, []);

  const commitSelection = useCallback((selection: ActiveSelection) => {
    if (sameQuoteSelection(activeRef.current, selection)) {
      activeRef.current = selection;
      return false;
    }
    if (activeRef.current?.source !== selection.source) {
      sideRef.current = "above";
    }
    activeRef.current = selection;
    setActive(selection);
    return true;
  }, []);

  const dismiss = useCallback(() => {
    if (dismissTimerRef.current !== undefined) {
      window.clearTimeout(dismissTimerRef.current);
      dismissTimerRef.current = undefined;
    }
    activeRef.current = null;
    sideRef.current = "above";
    updatePos(null);
    setActive(null);
    setArmed(false);
  }, [updatePos]);

  const updateSelection = useCallback(() => {
    const selection = readTextSelection(
      document.documentElement,
      document.getSelection(),
    );
    if (selection !== null) {
      if (dismissTimerRef.current !== undefined) {
        window.clearTimeout(dismissTimerRef.current);
        dismissTimerRef.current = undefined;
      }
      commitSelection(selection);
      return;
    }
    const current = activeRef.current;
    if (current !== null && selectionCoversSource(current.source)) return;
    if (current === null) {
      dismiss();
      return;
    }
    // Double-click select-all briefly collapses or overshoots before settling.
    if (dismissTimerRef.current !== undefined) return;
    dismissTimerRef.current = window.setTimeout(() => {
      dismissTimerRef.current = undefined;
      const again = readTextSelection(
        document.documentElement,
        document.getSelection(),
      );
      if (again !== null) {
        commitSelection(again);
        return;
      }
      const held = activeRef.current;
      if (held !== null && selectionCoversSource(held.source)) return;
      dismiss();
    }, 280);
  }, [commitSelection, dismiss]);

  // Track selection gestures but only surface the pill once the gesture ends.
  useEffect(() => {
    const root = document.documentElement;
    let pointerSelecting = false;
    let keyboardSelecting = false;
    let selectionChangedDuringGesture = false;
    const insideSurface = (event: Event) =>
      surfaceRef.current !== null && event.composedPath().includes(surfaceRef.current);

    let settleTimer: number | undefined;
    const settleSelection = () => {
      window.clearTimeout(settleTimer);
      settleTimer = window.setTimeout(() => {
        settleTimer = undefined;
        updateSelection();
      }, 80);
    };
    const pointerDown = (event: PointerEvent) => {
      if (insideSurface(event)) return;
      selectionChangedDuringGesture = false;
      pointerSelecting =
        event.button === 0 && root.contains(event.target as Node);
      const current = activeRef.current;
      const target = event.target;
      // Same bubble: keep the pill. Dismissing here is what made it blink
      // while adjusting the native selection or continuing a double-click.
      if (
        current !== null &&
        target instanceof Node &&
        (current.source === target || current.source.contains(target))
      ) {
        return;
      }
      if (event.detail < 2) {
        window.clearTimeout(settleTimer);
        settleTimer = undefined;
        dismiss();
      }
    };
    const endPointerGesture = (event: Event) => {
      if (!pointerSelecting) return;
      pointerSelecting = false;
      const detail = "detail" in event ? Number((event as PointerEvent).detail) : 1;
      // Wait for dblclick to expand CJK/block ranges before reading.
      if (detail >= 2) {
        settleSelection();
        return;
      }
      updateSelection();
    };
    const doubleClick = () => {
      pointerSelecting = false;
      settleSelection();
    };
    // IME and macOS chrome can blur/cancel the pointer without dropping the
    // range. Re-read the selection instead of hiding a still-valid quote.
    const releaseGesture = () => {
      pointerSelecting = false;
      keyboardSelecting = false;
      settleSelection();
    };
    const selectionChange = () => {
      if (pointerSelecting || keyboardSelecting) {
        selectionChangedDuringGesture = true;
        return;
      }
      if (selectionChangedDuringGesture) {
        selectionChangedDuringGesture = false;
      }
      settleSelection();
    };
    const keyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape") {
        pointerSelecting = false;
        keyboardSelecting = false;
        window.clearTimeout(settleTimer);
        settleTimer = undefined;
        dismiss();
        return;
      }
      if (insideSurface(event) || !root.contains(event.target as Node)) return;
      if (event.key === "Shift" || event.shiftKey) {
        keyboardSelecting = true;
      }
    };
    const keyUp = (event: KeyboardEvent) => {
      if (!keyboardSelecting || (event.key !== "Shift" && event.shiftKey)) return;
      keyboardSelecting = false;
      updateSelection();
    };

    document.addEventListener("selectionchange", selectionChange);
    document.addEventListener("pointerdown", pointerDown, true);
    document.addEventListener("pointerup", endPointerGesture, true);
    window.addEventListener("pointerup", endPointerGesture, true);
    window.addEventListener("mouseup", endPointerGesture, true);
    document.addEventListener("dblclick", doubleClick);
    document.addEventListener("pointercancel", releaseGesture, true);
    window.addEventListener("lostpointercapture", releaseGesture, true);
    document.addEventListener("keydown", keyDown);
    document.addEventListener("keyup", keyUp);
    window.addEventListener("blur", releaseGesture);
    return () => {
      window.clearTimeout(settleTimer);
      document.removeEventListener("selectionchange", selectionChange);
      document.removeEventListener("pointerdown", pointerDown, true);
      document.removeEventListener("pointerup", endPointerGesture, true);
      window.removeEventListener("pointerup", endPointerGesture, true);
      window.removeEventListener("mouseup", endPointerGesture, true);
      document.removeEventListener("dblclick", doubleClick);
      document.removeEventListener("pointercancel", releaseGesture, true);
      window.removeEventListener("lostpointercapture", releaseGesture, true);
      document.removeEventListener("keydown", keyDown);
      document.removeEventListener("keyup", keyUp);
      window.removeEventListener("blur", releaseGesture);
    };
  }, [dismiss, updateSelection]);

  useEffect(() => {
    if (active === null) setArmed(false);
  }, [active === null]);

  useEffect(() => {
    if (active === null || armed) return;
    const timer = window.setTimeout(() => setArmed(true), 400);
    return () => window.clearTimeout(timer);
  }, [active !== null, armed]);

  // Place the floating capsule above the first selected line and track scroll.
  useLayoutEffect(() => {
    if (active === null) {
      updatePos(null);
      return;
    }
    const place = () => {
      const current = activeRef.current;
      if (current === null) return;
      const root = document.documentElement;
      if (
        !root.isConnected ||
        !root.contains(current.source) ||
        current.source.closest(EXCLUDED_ANCESTOR_SELECTOR)
      ) {
        dismiss();
        return;
      }
      const anchor = firstLineBounds(current.range, current.source);
      // A missing rect for one frame is common while WebKit rebuilds the
      // range; keep the last spot instead of hiding and popping back.
      if (!anchor) return;
      if (anchor.bottom <= 0 || anchor.top >= window.innerHeight) {
        updatePos(null);
        return;
      }
      const surface = surfaceRef.current;
      const placed = quoteBarPlacement({
        anchor,
        barWidth: surface?.offsetWidth || 84,
        barHeight: surface?.offsetHeight || 28,
        viewportWidth: window.innerWidth,
        viewportHeight: window.innerHeight,
        side: sideRef.current,
      });
      sideRef.current = placed.side;
      if (!quoteBarMoved(posRef.current, placed.pos)) return;
      updatePos(placed.pos);
    };
    place();
    // Second pass after the portal knows its real width/height.
    const measure = window.requestAnimationFrame(place);
    let frame: number | undefined;
    const schedule = () => {
      if (frame !== undefined) return;
      frame = window.requestAnimationFrame(() => {
        frame = undefined;
        place();
      });
    };
    window.addEventListener("scroll", schedule, true);
    window.addEventListener("resize", schedule);
    return () => {
      window.removeEventListener("scroll", schedule, true);
      window.removeEventListener("resize", schedule);
      window.cancelAnimationFrame(measure);
      if (frame !== undefined) window.cancelAnimationFrame(frame);
    };
  }, [active, dismiss, updatePos]);

  const applyQuote = () => {
    if (!armed) return;
    const current =
      readTextSelection(document.documentElement, document.getSelection()) ??
      activeRef.current;
    if (current === null) {
      dismiss();
      return;
    }
    if (current.source.closest(".task-preview-card")) {
      ingestTaskQuote(current.text);
    } else {
      onQuoteRef.current(current.text);
    }
    document.getSelection()?.removeAllRanges();
    dismiss();
  };

  if (active === null) return null;
  return createPortal(
    <div
      ref={surfaceRef}
      className="quote-selection-bar"
      data-selection-action-bar=""
      style={{
        left: pos?.left ?? 0,
        top: pos?.top ?? 0,
        visibility: pos ? "visible" : "hidden",
        pointerEvents: armed ? "auto" : "none",
      }}
    >
      <button
        type="button"
        className="quote-selection-action"
        aria-label={t("quote.add")}
        onPointerDown={(event) => {
          event.preventDefault();
          event.stopPropagation();
        }}
        onClick={applyQuote}
      >
        {t("quote.add")}
      </button>
    </div>,
    document.body,
  );
}
