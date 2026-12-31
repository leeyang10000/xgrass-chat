import {
  useCallback,
  useEffect,
  useRef,
  useState,
  type RefObject,
} from "react";
import { isTauri } from "../desktopBridge.ts";
import { lastRoundOffscreen } from "./transcriptRounds.ts";

/** Stick when the latest row is within this many pixels of the fold. */
export const FOLLOW_BOTTOM_PX = 4;

export function distanceFromBottom(node: {
  scrollHeight: number;
  scrollTop: number;
  clientHeight: number;
}): number {
  return node.scrollHeight - node.scrollTop - node.clientHeight;
}

/** True when the scroller actually overflows (a scrollbar can appear). */
export function hasScrollbar(node: {
  scrollHeight: number;
  clientHeight: number;
}): boolean {
  return node.scrollHeight - node.clientHeight > FOLLOW_BOTTOM_PX;
}

/** Jump control: overflow plus the last conversation round fully off-screen. */
export function shouldShowBack(
  node: {
    scrollHeight: number;
    scrollTop: number;
    clientHeight: number;
  },
  lastTurnHidden = distanceFromBottom(node) > FOLLOW_BOTTOM_PX,
): boolean {
  return hasScrollbar(node) && lastTurnHidden;
}

/**
 * Apply one user (or overflow-anchor) scroll sample. Programmatic pins are
 * filtered before this so a restore+jump pair cannot look like "scrolled up".
 */
export function applyUserScroll(input: {
  following: boolean;
  scrollTop: number;
  previousTop: number;
  distance: number;
  overflow: boolean;
  lastTurnHidden: boolean;
}): { following: boolean; showBack: boolean } {
  const showBack = input.overflow && input.lastTurnHidden;
  if (input.distance <= FOLLOW_BOTTOM_PX) {
    return { following: true, showBack: false };
  }
  if (input.scrollTop < input.previousTop) {
    return { following: false, showBack };
  }
  if (input.following) {
    return { following: true, showBack: false };
  }
  return { following: false, showBack };
}

/**
 * Stick the transcript to the latest row until the user scrolls up. Content
 * growth never steals the viewport; a floating back-to-bottom control appears
 * once the last conversation round is fully off-screen.
 */
export function useFollowScroll(
  scrollRef: RefObject<HTMLElement | null>,
  { contentRef }: { contentRef?: RefObject<HTMLElement | null> } = {},
) {
  const followRef = useRef(true);
  const pinningRef = useRef(false);
  const pinClearFrameRef = useRef<number | null>(null);
  const lastScrollTopRef = useRef(0);
  const followFrameRef = useRef<number | null>(null);
  const [showBack, setShowBack] = useState(false);

  const armPin = useCallback(() => {
    pinningRef.current = true;
    if (pinClearFrameRef.current !== null) {
      window.cancelAnimationFrame(pinClearFrameRef.current);
    }
    // Two frames: the first programmatic scrollTop assignment can emit more
    // than one scroll event (restore then jump, overflow-anchor, flex shrink).
    pinClearFrameRef.current = window.requestAnimationFrame(() => {
      pinClearFrameRef.current = window.requestAnimationFrame(() => {
        pinClearFrameRef.current = null;
        pinningRef.current = false;
      });
    });
  }, []);

  const scrollTo = useCallback(
    (top?: number, smooth = false) => {
      const node = scrollRef.current;
      if (!node) return;
      const dest = top ?? node.scrollHeight;
      const reduceMotion =
        typeof window !== "undefined" &&
        window.matchMedia("(prefers-reduced-motion: reduce)").matches;
      armPin();
      if (smooth && !reduceMotion) {
        node.scrollTo({ top: dest, behavior: "smooth" });
      } else {
        node.scrollTop = dest;
      }
      lastScrollTopRef.current = node.scrollTop;
    },
    [armPin, scrollRef],
  );

  const scheduleFollow = useCallback(() => {
    if (followFrameRef.current !== null) return;
    followFrameRef.current = window.requestAnimationFrame(() => {
      followFrameRef.current = null;
      if (!followRef.current) return;
      scrollTo();
    });
  }, [scrollTo]);

  const lastTurnHidden = useCallback((node: HTMLElement) => lastRoundOffscreen(node), []);

  const syncBack = useCallback(() => {
    const node = scrollRef.current;
    setShowBack(node ? shouldShowBack(node, lastTurnHidden(node)) : false);
  }, [lastTurnHidden, scrollRef]);

  const handleScroll = useCallback((): "pin" | "user" => {
    const node = scrollRef.current;
    if (!node) return "user";
    if (pinningRef.current) {
      lastScrollTopRef.current = node.scrollTop;
      syncBack();
      return "pin";
    }
    const next = applyUserScroll({
      following: followRef.current,
      scrollTop: node.scrollTop,
      previousTop: lastScrollTopRef.current,
      distance: distanceFromBottom(node),
      overflow: hasScrollbar(node),
      lastTurnHidden: lastTurnHidden(node),
    });
    lastScrollTopRef.current = node.scrollTop;
    followRef.current = next.following;
    setShowBack(next.showBack);
    return "user";
  }, [lastTurnHidden, scrollRef, syncBack]);

  const pinFollow = useCallback(() => {
    followRef.current = true;
    setShowBack(false);
  }, []);

  const pinToBottom = useCallback(() => {
    pinFollow();
    scrollTo();
  }, [pinFollow, scrollTo]);

  /**
   * Open/restore path: land on the latest row now, and again after flex
   * layout, fonts, and restored composer chrome finish shrinking the scroller.
   * User scroll-up still wins because each jump checks followRef.
   */
  const stickOnOpen = useCallback(() => {
    pinToBottom();
    const jump = () => {
      if (followRef.current) scrollTo();
    };
    const frame = window.requestAnimationFrame(() => {
      jump();
      window.requestAnimationFrame(jump);
    });
    const timers = [80, 250, 800].map((ms) => window.setTimeout(jump, ms));
    return () => {
      window.cancelAnimationFrame(frame);
      for (const timer of timers) window.clearTimeout(timer);
    };
  }, [pinToBottom, scrollTo]);

  const backToBottom = useCallback(() => {
    pinFollow();
    scrollTo(undefined, !isTauri);
  }, [pinFollow, scrollTo]);

  const releaseFollow = useCallback(() => {
    followRef.current = false;
    syncBack();
  }, [syncBack]);

  useEffect(() => {
    const scroll = scrollRef.current;
    const content = contentRef?.current ?? null;
    let cancelled = false;
    const onResize = () => {
      if (cancelled) return;
      if (followRef.current) scrollTo();
      syncBack();
    };
    const observers: ResizeObserver[] = [];
    if (typeof ResizeObserver !== "undefined") {
      if (scroll) {
        const observer = new ResizeObserver(onResize);
        observer.observe(scroll);
        observers.push(observer);
      }
      if (content && content !== scroll) {
        const observer = new ResizeObserver(onResize);
        observer.observe(content);
        observers.push(observer);
      }
    }
    window.addEventListener("resize", onResize);
    void document.fonts?.ready.then(onResize);
    return () => {
      cancelled = true;
      for (const observer of observers) observer.disconnect();
      window.removeEventListener("resize", onResize);
    };
  }, [contentRef, scrollRef, scrollTo, syncBack]);

  useEffect(() => {
    return () => {
      if (followFrameRef.current !== null) {
        window.cancelAnimationFrame(followFrameRef.current);
      }
      if (pinClearFrameRef.current !== null) {
        window.cancelAnimationFrame(pinClearFrameRef.current);
      }
    };
  }, []);

  return {
    showBack,
    followRef,
    scrollTo,
    scheduleFollow,
    handleScroll,
    backToBottom,
    pinFollow,
    pinToBottom,
    stickOnOpen,
    releaseFollow,
  };
}
