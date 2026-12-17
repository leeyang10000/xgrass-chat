import { useCallback, useEffect, useLayoutEffect, useRef, useState } from "react";
import type {
  PointerEvent as ReactPointerEvent,
  ReactNode,
  RefObject,
  SyntheticEvent as ReactSyntheticEvent,
} from "react";
import { createPortal } from "react-dom";

/** Preview opacity transition, card cap, side inset, gap and pointer grace. */
const PREVIEW_FADE_MS = 100;
const PREVIEW_MAX_HEIGHT = 420;
const PREVIEW_INSET = 24;
const ANCHOR_GAP = 8;
const VIEWPORT_MARGIN = 8;
const POINTER_GRACE_MS = 200;

interface CardPosition {
  left: number;
  top: number;
  width: number;
  maxHeight: number;
}

/**
 * Lightweight preview variant of DSH's HoverCard: 500ms hover dwell, no touch
 * trigger, 100ms fade-out, 200ms pointer grace across the gap, preferred above
 * the anchor, width = width anchor - 48px, max-height 420px. Escape or pressing
 * the anchor dismisses it. The portaled card stays pointer-hoverable so the
 * user can move onto it to keep it open.
 */
export function HoverCard({
  anchor,
  content,
  openDelayMs = 500,
  widthAnchorRef,
  disabled = false,
}: {
  anchor: ReactNode;
  content: ReactNode;
  openDelayMs?: number;
  widthAnchorRef?: RefObject<HTMLElement | null>;
  disabled?: boolean;
}) {
  const rootRef = useRef<HTMLSpanElement>(null);
  const cardRef = useRef<HTMLDivElement>(null);
  const portalRef = useRef<HTMLSpanElement>(null);
  const timerRef = useRef<ReturnType<typeof setTimeout> | null>(null);
  const graceRef = useRef<ReturnType<typeof setTimeout> | null>(null);
  const hoveredRef = useRef(false);
  const prevDisabledRef = useRef(disabled);
  const mountedRef = useRef(true);
  const [phase, setPhase] = useState<"closed" | "open" | "closing">("closed");
  const [pos, setPos] = useState<CardPosition | null>(null);
  const open = phase !== "closed";
  const closing = phase === "closing";
  const positioned = pos !== null;

  const clearTimer = useCallback(() => {
    if (timerRef.current !== null) {
      clearTimeout(timerRef.current);
      timerRef.current = null;
    }
  }, []);

  const cancelGrace = useCallback(() => {
    if (graceRef.current !== null) {
      clearTimeout(graceRef.current);
      graceRef.current = null;
    }
  }, []);

  const close = useCallback(() => {
    setPhase((current) => (current === "closed" ? current : "closing"));
  }, []);

  const dismissNow = useCallback(() => {
    clearTimer();
    cancelGrace();
    setPhase("closed");
  }, [cancelGrace, clearTimer]);

  const armGrace = useCallback(() => {
    cancelGrace();
    graceRef.current = setTimeout(() => {
      graceRef.current = null;
      close();
    }, POINTER_GRACE_MS);
  }, [cancelGrace, close]);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
      clearTimer();
      cancelGrace();
    };
  }, [cancelGrace, clearTimer]);

  useEffect(() => {
    if (!closing) return;
    const timer = setTimeout(() => {
      if (mountedRef.current) setPhase("closed");
    }, PREVIEW_FADE_MS);
    return () => clearTimeout(timer);
  }, [closing]);

  useEffect(() => {
    const wasDisabled = prevDisabledRef.current;
    prevDisabledRef.current = disabled;
    if (disabled) {
      dismissNow();
      return;
    }
    if (wasDisabled && hoveredRef.current) {
      cancelGrace();
      clearTimer();
      timerRef.current = setTimeout(() => {
        timerRef.current = null;
        if (mountedRef.current) setPhase("open");
      }, openDelayMs);
    }
  }, [cancelGrace, clearTimer, disabled, dismissNow, openDelayMs]);

  useEffect(() => {
    if (!open) return;
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key !== "Escape") return;
      clearTimer();
      cancelGrace();
      close();
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [cancelGrace, clearTimer, close, open]);

  // Fixed position from the anchor rect before paint; re-measure once the
  // portaled card mounts and whenever the anchor, card or container resizes.
  useLayoutEffect(() => {
    if (!open) {
      setPos(null);
      return;
    }
    const place = () => {
      const wrapper = rootRef.current;
      if (wrapper === null) return;
      if (wrapper.closest("[inert], [hidden]") !== null) {
        dismissNow();
        return;
      }
      const rect = wrapper.getBoundingClientRect();
      const bounds = widthAnchorRef?.current?.getBoundingClientRect() ?? rect;
      const width = Math.max(
        0,
        Math.min(
          bounds.width - PREVIEW_INSET * 2,
          window.innerWidth - VIEWPORT_MARGIN * 2,
        ),
      );
      const measured = cardRef.current?.offsetHeight ?? 0;
      const belowTop = Math.max(VIEWPORT_MARGIN, rect.bottom + ANCHOR_GAP);
      const above = Math.max(0, rect.top - ANCHOR_GAP - VIEWPORT_MARGIN);
      const below = Math.max(0, window.innerHeight - belowTop - VIEWPORT_MARGIN);
      const onTop = above >= Math.min(PREVIEW_MAX_HEIGHT, below);
      const maxHeight = Math.max(
        0,
        Math.min(PREVIEW_MAX_HEIGHT, onTop ? above : below),
      );
      const left = Math.max(
        VIEWPORT_MARGIN,
        Math.min(
          bounds.left + PREVIEW_INSET,
          window.innerWidth - width - VIEWPORT_MARGIN,
        ),
      );
      const top = onTop
        ? Math.max(
            VIEWPORT_MARGIN,
            rect.top - Math.min(measured, maxHeight) - ANCHOR_GAP,
          )
        : belowTop;
      setPos((current) =>
        current !== null &&
        current.left === left &&
        current.top === top &&
        current.width === width &&
        current.maxHeight === maxHeight
          ? current
          : { left, top, width, maxHeight },
      );
    };
    place();
    const observer =
      typeof ResizeObserver !== "undefined" ? new ResizeObserver(place) : null;
    for (const element of [
      cardRef.current,
      rootRef.current,
      widthAnchorRef?.current,
    ]) {
      if (element) observer?.observe(element);
    }
    window.addEventListener("scroll", place, true);
    window.addEventListener("resize", place);
    return () => {
      observer?.disconnect();
      window.removeEventListener("scroll", place, true);
      window.removeEventListener("resize", place);
    };
  }, [dismissNow, open, positioned, widthAnchorRef]);

  const onAnchorPointerEnter = (event: ReactPointerEvent<HTMLSpanElement>) => {
    if (event.pointerType === "touch") return;
    if (
      event.pointerType === "mouse" &&
      typeof window.matchMedia === "function" &&
      !window.matchMedia("(any-hover: hover)").matches
    ) {
      return;
    }
    hoveredRef.current = true;
    if (disabled) return;
    cancelGrace();
    if (open) {
      setPhase("open");
      return;
    }
    clearTimer();
    timerRef.current = setTimeout(() => {
      timerRef.current = null;
      if (mountedRef.current) setPhase("open");
    }, openDelayMs);
  };

  const onAnchorPointerLeave = () => {
    hoveredRef.current = false;
    clearTimer();
    if (open) armGrace();
  };

  const dismissFromAnchor = (event: ReactSyntheticEvent<HTMLSpanElement>) => {
    if (portalRef.current?.contains(event.target as Node)) return;
    hoveredRef.current = false;
    dismissNow();
  };

  const card =
    open && pos !== null ? (
      <div
        ref={cardRef}
        className="hover-card-preview"
        data-closing={closing || undefined}
        style={{
          left: pos.left,
          top: pos.top,
          width: pos.width,
          maxHeight: pos.maxHeight,
        }}
        onPointerEnter={(event) => {
          if (event.pointerType === "touch") return;
          cancelGrace();
        }}
        onPointerLeave={(event) => {
          if (event.pointerType === "touch") return;
          armGrace();
        }}
      >
        {content}
      </div>
    ) : null;

  return (
    <span
      ref={rootRef}
      className="hover-card-root"
      onPointerEnter={onAnchorPointerEnter}
      onPointerLeave={onAnchorPointerLeave}
      onPointerDownCapture={dismissFromAnchor}
      onClickCapture={dismissFromAnchor}
    >
      {anchor}
      {open
        ? createPortal(
            <span ref={portalRef} className="hover-card-portal">
              {card}
            </span>,
            document.body,
          )
        : null}
    </span>
  );
}
