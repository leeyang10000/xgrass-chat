import {
  useCallback,
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
  type RefObject,
} from "react";

/** Stick when the latest row is within this many pixels of the fold. */
export const FOLLOW_BOTTOM_PX = 4;

/** Show jump-to-bottom once slack is at least this fraction of the viewport. */
export const SHOW_BACK_VIEWPORT_FRACTION = 0.5;

export function distanceFromBottom(node: {
  scrollHeight: number;
  scrollTop: number;
  clientHeight: number;
}): number {
  return node.scrollHeight - node.scrollTop - node.clientHeight;
}

/** Largest `scrollTop` the browser will keep without elastic overscroll. */
export function maxScrollTop(node: {
  scrollHeight: number;
  clientHeight: number;
}): number {
  return Math.max(0, node.scrollHeight - node.clientHeight);
}

/**
 * True when this wheel delta cannot move `node` because it is already at that
 * edge (or does not overflow). Used to stop WKWebView rubber-banding the page.
 */
export function shouldPreventEdgeWheel(
  node: {
    scrollHeight: number;
    scrollTop: number;
    clientHeight: number;
  },
  deltaY: number,
): boolean {
  if (!Number.isFinite(deltaY) || deltaY === 0) return false;
  if (!hasScrollbar(node)) return true;
  if (deltaY > 0) return distanceFromBottom(node) <= FOLLOW_BOTTOM_PX;
  return node.scrollTop <= FOLLOW_BOTTOM_PX;
}

function isVerticalScroller(el: HTMLElement): boolean {
  const overflowY = window.getComputedStyle(el).overflowY;
  if (overflowY !== "auto" && overflowY !== "scroll" && overflowY !== "overlay") {
    return false;
  }
  return el.scrollHeight - el.clientHeight > 1;
}

/** True when some scroller between `start` and `root` can still move this way. */
export function wheelCanScrollFrom(
  start: EventTarget | null,
  root: HTMLElement,
  deltaY: number,
): boolean {
  let el: Element | null = start instanceof Element ? start : null;
  while (el) {
    if (
      el instanceof HTMLElement &&
      isVerticalScroller(el) &&
      !shouldPreventEdgeWheel(el, deltaY)
    ) {
      return true;
    }
    if (el === root) break;
    el = el.parentElement;
  }
  return false;
}

/** True when the scroller actually overflows (a scrollbar can appear). */
export function hasScrollbar(node: {
  scrollHeight: number;
  clientHeight: number;
}): boolean {
  return node.scrollHeight - node.clientHeight > FOLLOW_BOTTOM_PX;
}

/** Jump control: overflow plus at least half a viewport above the latest row. */
export function shouldShowBack(node: {
  scrollHeight: number;
  scrollTop: number;
  clientHeight: number;
}): boolean {
  return (
    hasScrollbar(node) &&
    node.clientHeight > 0 &&
    distanceFromBottom(node) >= node.clientHeight * SHOW_BACK_VIEWPORT_FRACTION
  );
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
  viewportHeight: number;
  showBack?: boolean;
}): { following: boolean; showBack: boolean } {
  const far =
    input.overflow &&
    input.viewportHeight > 0 &&
    input.distance >= input.viewportHeight * SHOW_BACK_VIEWPORT_FRACTION;
  if (input.distance <= FOLLOW_BOTTOM_PX) {
    return { following: true, showBack: false };
  }
  const showBack = far || Boolean(input.showBack);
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
 * once slack is about half a viewport above the latest row.
 */
export function useFollowScroll(
  scrollRef: RefObject<HTMLElement | null>,
  { contentRef, active = true }: {
    contentRef?: RefObject<HTMLElement | null>;
    active?: boolean;
  } = {},
) {
  const viewportRef = useRef<HTMLDivElement>(null);
  const headerRef = useRef<HTMLElement>(null);
  const composerRef = useRef<HTMLDivElement>(null);

  const followRef = useRef(true);
  const showBackRef = useRef(false);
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
      const dest = top ?? maxScrollTop(node);
      const reduceMotion =
        typeof window !== "undefined" &&
        window.matchMedia("(prefers-reduced-motion: reduce)").matches;
      // Writing an out-of-range or identical scrollTop on WKWebView rubber-bands
      // one frame, which looks like a page flash when already at the bottom.
      if (!smooth && Math.abs(node.scrollTop - dest) <= FOLLOW_BOTTOM_PX) {
        lastScrollTopRef.current = node.scrollTop;
        return;
      }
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

  const syncBack = useCallback(() => {
    const node = scrollRef.current;
    if (!node || followRef.current) {
      showBackRef.current = false;
      setShowBack(false);
      return;
    }
    const atBottom = distanceFromBottom(node) <= FOLLOW_BOTTOM_PX;
    const next = !atBottom && (shouldShowBack(node) || showBackRef.current);
    showBackRef.current = next;
    setShowBack(next);
  }, [scrollRef]);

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
      viewportHeight: node.clientHeight,
      showBack: showBackRef.current,
    });
    lastScrollTopRef.current = node.scrollTop;
    followRef.current = next.following;
    showBackRef.current = next.showBack;
    setShowBack(next.showBack);
    return "user";
  }, [scrollRef]);

  const pinFollow = useCallback(() => {
    followRef.current = true;
    showBackRef.current = false;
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
    // Composer overlay, images, and fonts keep changing the scroller after
    // the first paint; keep pinning until those settle unless the user leaves.
    const timers = [80, 250, 800, 1600].map((ms) => window.setTimeout(jump, ms));
    return () => {
      window.cancelAnimationFrame(frame);
      for (const timer of timers) window.clearTimeout(timer);
    };
  }, [pinToBottom, scrollTo]);

  const backToBottom = useCallback(() => {
    pinFollow();
    const jump = () => {
      if (!followRef.current) return;
      const node = scrollRef.current;
      if (!node) return;
      // Assign past the end so the browser clamps to the true max. Smooth
      // `scrollTo` plus scroll-padding on mobile stops about a composer short.
      node.scrollTop = node.scrollHeight;
      lastScrollTopRef.current = node.scrollTop;
    };
    armPin();
    jump();
    window.requestAnimationFrame(() => {
      jump();
      window.requestAnimationFrame(jump);
    });
    window.setTimeout(jump, 80);
    window.setTimeout(jump, 250);
  }, [armPin, pinFollow, scrollRef]);

  const releaseFollow = useCallback(() => {
    followRef.current = false;
    syncBack();
  }, [syncBack]);

  useEffect(() => {
    const onWheel = (event: WheelEvent) => {
      const scroll = scrollRef.current;
      if (!scroll) return;
      if (event.ctrlKey || event.defaultPrevented) return;
      if (Math.abs(event.deltaY) < Math.abs(event.deltaX)) return;
      const target = event.target;
      if (target instanceof Node && !scroll.contains(target) && target !== scroll) {
        return;
      }
      if (wheelCanScrollFrom(target, scroll, event.deltaY)) return;
      event.preventDefault();
    };
    document.addEventListener("wheel", onWheel, { passive: false });
    return () => document.removeEventListener("wheel", onWheel);
  }, [scrollRef]);

  useLayoutEffect(() => {
    const scroll = scrollRef.current;
    const header = headerRef.current;
    const composer = composerRef.current;
    if (!active || !scroll) return;

    const applyInsetVars = (node: HTMLElement | null) => {
      if (!node) return;
      if (header) {
        node.style.setProperty("--chat-header-height", `${header.offsetHeight}px`);
      }
      if (composer) {
        node.style.setProperty("--chat-composer-height", `${composer.offsetHeight}px`);
      }
    };
    const syncInsets = () => {
      applyInsetVars(scroll);
      applyInsetVars(viewportRef.current);
      // Padding uses these variables. Wait one frame so maxScrollTop matches
      // the new composer height before pinning (ResizeObserver on the scroller
      // does not fire when only padding changes).
      if (followRef.current) {
        window.requestAnimationFrame(() => {
          if (followRef.current) scrollTo();
        });
      }
      syncBack();
    };
    syncInsets();
    const observer = typeof ResizeObserver !== "undefined" ? new ResizeObserver(syncInsets) : null;
    if (header) observer?.observe(header);
    if (composer) observer?.observe(composer);
    return () => {
      observer?.disconnect();
      for (const node of [scroll, viewportRef.current]) {
        node?.style.removeProperty("--chat-header-height");
        node?.style.removeProperty("--chat-composer-height");
      }
    };
  }, [active, scrollRef, scrollTo, syncBack]);

  useEffect(() => {
    if (!active) return;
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
  }, [active, contentRef, scrollRef, scrollTo, syncBack]);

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
    viewportRef,
    headerRef,
    composerRef,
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
