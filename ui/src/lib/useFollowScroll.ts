import {
  useCallback,
  useEffect,
  useRef,
  useState,
  type RefObject,
} from "react";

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

  const scrollTo = useCallback((top?: number, smooth = false) => {
    const node = scrollRef.current;
    if (!node) return;
    const dest = top ?? node.scrollHeight;
    const reduceMotion =
      typeof window !== "undefined" &&
      window.matchMedia("(prefers-reduced-motion: reduce)").matches;
    pinningRef.current = true;
    if (smooth && !reduceMotion) {
      node.scrollTo({ top: dest, behavior: "smooth" });
    } else {
      node.scrollTop = dest;
    }
    lastScrollTopRef.current = node.scrollTop;
    if (pinClearFrameRef.current === null) {
      pinClearFrameRef.current = window.requestAnimationFrame(() => {
        pinClearFrameRef.current = null;
        pinningRef.current = false;
      });
    }
  }, [scrollRef]);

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
      pinningRef.current = false;
      return "pin";
    }
    const distance = node.scrollHeight - node.scrollTop - node.clientHeight;
    const previousTop = lastScrollTopRef.current;
    lastScrollTopRef.current = node.scrollTop;
    if (distance <= 4) {
      followRef.current = true;
      setShowBack(false);
    } else if (node.scrollTop < previousTop) {
      followRef.current = false;
      setShowBack(distance >= 140);
    } else if (!followRef.current) {
      setShowBack(distance >= 140);
    }
    return "user";
  }, [scrollRef]);

  const backToBottom = useCallback(() => {
    followRef.current = true;
    setShowBack(false);
    scrollTo(undefined, true);
  }, [scrollTo]);

  const pinFollow = useCallback(() => {
    followRef.current = true;
    setShowBack(false);
  }, []);

  const releaseFollow = useCallback(() => {
    followRef.current = false;
    setShowBack(true);
  }, []);

  useEffect(() => {
    const content = contentRef?.current;
    if (!content || typeof ResizeObserver === "undefined") return;
    const observer = new ResizeObserver(() => {
      if (followRef.current) scrollTo();
    });
    observer.observe(content);
    return () => observer.disconnect();
  }, [contentRef, scrollTo]);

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
    releaseFollow,
  };
}
