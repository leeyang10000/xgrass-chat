import {
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  type CSSProperties,
  type RefObject,
} from "react";
import {
  activeTranscriptRound,
  cssEscape,
  flyoutNeedsOlder,
  transcriptRoundMarkers,
  TURN_RAIL_VISIBLE,
} from "../lib/transcriptRounds";
import { useLocale } from "../lib/locale";
import type { Entry } from "../types";

/**
 * Codex-style round ticks on the right of a transcript. Many rounds compress
 * into a minimap; hover opens a label list capped at ten visible rows.
 * When the host still has older pages, scrolling the flyout to the top (or
 * hovering a list that cannot scroll yet) loads the next history page.
 */
export function TurnRail({
  entries,
  scrollRef,
  onJump,
  onLoadOlder,
  hasOlder = false,
  loadingOlder = false,
}: {
  entries: Entry[];
  scrollRef: RefObject<HTMLElement | null>;
  onJump: (id: string) => void;
  onLoadOlder?: () => void;
  hasOlder?: boolean;
  loadingOlder?: boolean;
}) {
  const { t } = useLocale();
  const railRef = useRef<HTMLElement>(null);
  const flyoutRef = useRef<HTMLDivElement>(null);
  const onLoadOlderRef = useRef(onLoadOlder);
  onLoadOlderRef.current = onLoadOlder;
  const flyoutSnapRef = useRef({ count: 0, height: 0, top: 0 });
  const rounds = useMemo(() => transcriptRoundMarkers(entries), [entries]);
  const [activeId, setActiveId] = useState<string | null>(
    rounds[rounds.length - 1]?.id ?? null,
  );
  const [hoverId, setHoverId] = useState<string | null>(null);
  const [railActive, setRailActive] = useState(false);

  useEffect(() => {
    const root = scrollRef.current;
    if (!root || rounds.length === 0) return;
    const sync = () => setActiveId(activeTranscriptRound(root, rounds));
    sync();
    root.addEventListener("scroll", sync, { passive: true });
    return () => root.removeEventListener("scroll", sync);
  }, [rounds, scrollRef]);

  const focusId = hoverId ?? activeId;

  useEffect(() => {
    const root = flyoutRef.current;
    if (!root || !focusId) return;
    const row = root.querySelector(`[data-round-id="${cssEscape(focusId)}"]`);
    if (!(row instanceof HTMLElement)) return;
    const rowRect = row.getBoundingClientRect();
    const rootRect = root.getBoundingClientRect();
    const pad = 8;
    if (rowRect.top < rootRect.top + pad) {
      root.scrollTop += rowRect.top - rootRect.top - pad;
    } else if (rowRect.bottom > rootRect.bottom - pad) {
      root.scrollTop += rowRect.bottom - rootRect.bottom + pad;
    }
  }, [focusId]);

  const requestOlder = () => {
    if (!hasOlder) return;
    const flyout = flyoutRef.current;
    if (!flyout || !flyoutNeedsOlder(flyout)) return;
    onLoadOlderRef.current?.();
  };

  useLayoutEffect(() => {
    const flyout = flyoutRef.current;
    if (!flyout) return;
    const prev = flyoutSnapRef.current;
    if (rounds.length > prev.count && prev.height > 0) {
      const delta = flyout.scrollHeight - prev.height;
      if (delta > 0) flyout.scrollTop = prev.top + delta;
    }
    flyoutSnapRef.current = {
      count: rounds.length,
      height: flyout.scrollHeight,
      top: flyout.scrollTop,
    };
    if (railActive && hasOlder && flyoutNeedsOlder(flyout)) {
      onLoadOlderRef.current?.();
    }
  }, [rounds.length, railActive, hasOlder]);

  useEffect(() => {
    const rail = railRef.current;
    const flyout = flyoutRef.current;
    if (!rail || !flyout) return;
    const onWheel = (event: WheelEvent) => {
      if (!rail.matches(":hover, :focus-within")) return;
      const canScroll = flyout.scrollHeight > flyout.clientHeight;
      if (!canScroll) {
        if (event.deltaY < 0 && hasOlder) {
          event.preventDefault();
          onLoadOlderRef.current?.();
        }
        return;
      }
      if (event.target instanceof Node && flyout.contains(event.target)) return;
      event.preventDefault();
      flyout.scrollTop += event.deltaY;
      if (flyoutNeedsOlder(flyout)) onLoadOlderRef.current?.();
    };
    rail.addEventListener("wheel", onWheel, { passive: false });
    return () => rail.removeEventListener("wheel", onWheel);
  }, [rounds.length, hasOlder]);

  const hoverRoundAt = (clientX: number, clientY: number) => {
    const el = document.elementFromPoint(clientX, clientY);
    if (!(el instanceof Element)) return;
    const target = el.closest(".turn-rail-row, .turn-rail-tick");
    if (target instanceof HTMLElement && target.dataset.roundId) {
      setHoverId(target.dataset.roundId);
    }
  };

  const rememberFlyoutScroll = () => {
    const flyout = flyoutRef.current;
    if (!flyout) return;
    flyoutSnapRef.current = {
      count: rounds.length,
      height: flyout.scrollHeight,
      top: flyout.scrollTop,
    };
  };

  if (rounds.length === 0) return null;

  return (
    <nav
      ref={railRef}
      className="turn-rail"
      data-dense={rounds.length > TURN_RAIL_VISIBLE || undefined}
      style={{ "--turn-rail-visible": String(TURN_RAIL_VISIBLE) } as CSSProperties}
      aria-label={t("app.turnRail")}
      onMouseEnter={() => setRailActive(true)}
      onMouseLeave={() => {
        setHoverId(null);
        setRailActive(false);
      }}
      onFocusCapture={() => setRailActive(true)}
      onBlurCapture={(event) => {
        const next = event.relatedTarget;
        if (next instanceof Node && event.currentTarget.contains(next)) return;
        setRailActive(false);
      }}
      onMouseMove={(event) => hoverRoundAt(event.clientX, event.clientY)}
    >
      <div className="turn-rail-ticks" role="presentation">
        {rounds.map((round, index) => {
          const label = round.label || t("app.turnRailUntitled", { index: index + 1 });
          const current = round.id === activeId;
          return (
            <button
              key={round.id}
              type="button"
              className="turn-rail-tick"
              data-round-id={round.id}
              aria-label={t("app.turnRailJump", { label })}
              aria-current={current ? "true" : undefined}
              data-hover={round.id === hoverId || undefined}
              onMouseEnter={() => setHoverId(round.id)}
              onFocus={() => setHoverId(round.id)}
              onClick={() => onJump(round.id)}
            >
              <span className="turn-rail-mark" aria-hidden="true" />
            </button>
          );
        })}
      </div>
      <div
        ref={flyoutRef}
        className="turn-rail-flyout"
        role="presentation"
        onScroll={() => {
          rememberFlyoutScroll();
          requestOlder();
        }}
        onWheel={(event) => {
          const { clientX, clientY } = event;
          requestAnimationFrame(() => hoverRoundAt(clientX, clientY));
          if (event.deltaY < 0) requestOlder();
        }}
      >
        {loadingOlder ? (
          <div className="turn-rail-loading" aria-live="polite">
            {t("app.loadingOlder")}
          </div>
        ) : null}
        {rounds.map((round, index) => {
          const label = round.label || t("app.turnRailUntitled", { index: index + 1 });
          const current = round.id === activeId;
          return (
            <button
              key={round.id}
              type="button"
              className="turn-rail-row"
              data-round-id={round.id}
              tabIndex={-1}
              aria-hidden="true"
              aria-current={current ? "true" : undefined}
              data-hover={round.id === hoverId || undefined}
              onMouseEnter={() => setHoverId(round.id)}
              onClick={() => onJump(round.id)}
            >
              <span className="turn-rail-label">{label}</span>
              <span className="turn-rail-mark" aria-hidden="true" />
            </button>
          );
        })}
      </div>
    </nav>
  );
}
