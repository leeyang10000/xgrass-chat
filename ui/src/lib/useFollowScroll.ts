import {
  useCallback,
  useEffect,
  useRef,
  useState,
  type RefObject,
} from "react";

/** Stick when the latest row is within this many pixels of the fold. */
export const FOLLOW_BOTTOM_PX = 4;
/** Show the back-to-bottom control once the user is this far from the end. */
export const SHOW_BACK_PX = 140;

export function distanceFromBottom(node: {
  scrollHeight: number;
  scrollTop: number;
  clientHeight: number;
}): number {
  return node.scrollHeight - node.scrollTop - node.clientHeight;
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
}): { following: boolean; showBack: boolean } {
  if (input.distance <= FOLLOW_BOTTOM_PX) {
    return { following: true, showBack: false };
  }
  if (input.scrollTop < input.previousTop) {
    return {
      following: false,
      showBack: input.distance >= SHOW_BACK_PX,
    };
  }
  if (input.following) {
    return { following: true, showBack: false };
  }
  return {
    following: false,
    showBack: input.distance >= SHOW_BACK_PX,
  };
}

/**
 * Stick the transcript to the latest row until the user scrolls up. Content
 * growth never steals the viewport; a floating back-to-bottom control appears
 * once they are far enough from the end.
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

  const handleScroll = useCallback((): "pin" | "user" => {
    const node = scrollRef.current;
    if (!node) return "user";
    if (pinningRef.current) {
      lastScrollTopRef.current = node.scrollTop;
      return "pin";
    }
    const next = applyUserScroll({
      following: followRef.current,
      scrollTop: node.scrollTop,
      previousTop: lastScrollTopRef.current,
      distance: distanceFromBottom(node),
    });
    lastScrollTopRef.current = node.scrollTop;
    followRef.current = next.following;
    setShowBack(next.showBack);
    return "user";
  }, [scrollRef]);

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
    scrollTo(undefined, true);
  }, [pinFollow, scrollTo]);

  const releaseFollow = useCallback(() => {
    followRef.current = false;
    setShowBack(true);
  }, []);

  useEffect(() => {
    const scroll = scrollRef.current;
    const content = contentRef?.current ?? null;
    let cancelled = false;
    const onResize = () => {
      if (cancelled || !followRef.current) return;
      scrollTo();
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
  }, [contentRef, scrollRef, scrollTo]);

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
