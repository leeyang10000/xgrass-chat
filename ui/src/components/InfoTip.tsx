import { useCallback, useEffect, useId, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { Info } from "lucide-react";

const OPEN_DELAY_MS = 180;
const EDGE_MARGIN = 12;

interface TipPosition {
  left: number;
  top: number;
  above: boolean;
}

/**
 * Tiny Info icon with a short hover/focus tooltip. Deliberately not HoverCard:
 * the tip is a one-line explanation with a ~180ms delay, not a preview card.
 */
export function InfoTip({
  text,
  className,
}: {
  text: string;
  className?: string;
}) {
  const buttonRef = useRef<HTMLButtonElement>(null);
  const timerRef = useRef<ReturnType<typeof setTimeout> | null>(null);
  const tipId = useId();
  const [position, setPosition] = useState<TipPosition | null>(null);

  const clearTimer = useCallback(() => {
    if (timerRef.current !== null) {
      clearTimeout(timerRef.current);
      timerRef.current = null;
    }
  }, []);

  const hideNow = useCallback(() => {
    clearTimer();
    setPosition(null);
  }, [clearTimer]);

  const place = useCallback(() => {
    const button = buttonRef.current;
    if (!button) return;
    const rect = button.getBoundingClientRect();
    const half = Math.min(132, Math.max(0, (window.innerWidth - EDGE_MARGIN * 2) / 2));
    const left = Math.max(
      EDGE_MARGIN + half,
      Math.min(rect.left + rect.width / 2, window.innerWidth - EDGE_MARGIN - half),
    );
    const above = rect.bottom + 120 > window.innerHeight && rect.top > 120;
    setPosition({
      left,
      top: above ? rect.top - 8 : rect.bottom + 8,
      above,
    });
  }, []);

  const scheduleShow = useCallback(() => {
    clearTimer();
    timerRef.current = setTimeout(() => {
      timerRef.current = null;
      place();
    }, OPEN_DELAY_MS);
  }, [clearTimer, place]);

  useEffect(() => {
    if (!position) return;
    const dismiss = () => setPosition(null);
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape") dismiss();
    };
    const onPointerDown = (event: PointerEvent) => {
      const target = event.target;
      if (target instanceof Node && buttonRef.current?.contains(target)) return;
      dismiss();
    };
    window.addEventListener("scroll", dismiss, true);
    window.addEventListener("resize", dismiss);
    window.addEventListener("keydown", onKeyDown);
    window.addEventListener("pointerdown", onPointerDown, true);
    return () => {
      window.removeEventListener("scroll", dismiss, true);
      window.removeEventListener("resize", dismiss);
      window.removeEventListener("keydown", onKeyDown);
      window.removeEventListener("pointerdown", onPointerDown, true);
    };
  }, [position]);

  useEffect(
    () => () => {
      clearTimer();
    },
    [clearTimer],
  );

  const open = position !== null;

  return (
    <span className={className ? `info-tip ${className}` : "info-tip"}>
      <button
        ref={buttonRef}
        type="button"
        className="info-tip-button"
        data-open={open || undefined}
        aria-label={text}
        aria-describedby={open ? tipId : undefined}
        onMouseEnter={scheduleShow}
        onMouseLeave={hideNow}
        onFocus={scheduleShow}
        onBlur={hideNow}
        onClick={(event) => event.preventDefault()}
      >
        <Info size={14} aria-hidden="true" />
      </button>
      {open
        ? createPortal(
            <span
              id={tipId}
              role="tooltip"
              className="info-tip-bubble"
              data-above={position.above || undefined}
              style={{ left: position.left, top: position.top }}
            >
              {text}
            </span>,
            document.body,
          )
        : null}
    </span>
  );
}
