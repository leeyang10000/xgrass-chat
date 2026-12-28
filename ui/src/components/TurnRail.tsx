import {
  useEffect,
  useMemo,
  useRef,
  useState,
  type CSSProperties,
  type RefObject,
} from "react";
import {
  activeTranscriptRound,
  cssEscape,
  transcriptRoundMarkers,
  TURN_RAIL_VISIBLE,
} from "../lib/transcriptRounds";
import { useLocale } from "../lib/locale";
import type { Entry } from "../types";

/**
 * Codex-style round ticks on the right of a transcript. Many rounds compress
 * into a minimap; hover opens a label list capped at ten visible rows.
 */
export function TurnRail({
  entries,
  scrollRef,
  onJump,
}: {
  entries: Entry[];
  scrollRef: RefObject<HTMLElement | null>;
  onJump: (id: string) => void;
}) {
  const { t } = useLocale();
  const railRef = useRef<HTMLElement>(null);
  const flyoutRef = useRef<HTMLDivElement>(null);
  const rounds = useMemo(() => transcriptRoundMarkers(entries), [entries]);
  const [activeId, setActiveId] = useState<string | null>(
    rounds[rounds.length - 1]?.id ?? null,
  );
  const [hoverId, setHoverId] = useState<string | null>(null);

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
  }, [focusId, rounds.length]);

  useEffect(() => {
    const rail = railRef.current;
    const flyout = flyoutRef.current;
    if (!rail || !flyout) return;
    const onWheel = (event: WheelEvent) => {
      if (!rail.matches(":hover, :focus-within")) return;
      if (flyout.scrollHeight <= flyout.clientHeight) return;
      if (event.target instanceof Node && flyout.contains(event.target)) return;
      event.preventDefault();
      flyout.scrollTop += event.deltaY;
    };
    rail.addEventListener("wheel", onWheel, { passive: false });
    return () => rail.removeEventListener("wheel", onWheel);
  }, [rounds.length]);

  const hoverRoundAt = (clientX: number, clientY: number) => {
    const el = document.elementFromPoint(clientX, clientY);
    if (!(el instanceof Element)) return;
    const target = el.closest(".turn-rail-row, .turn-rail-tick");
    if (target instanceof HTMLElement && target.dataset.roundId) {
      setHoverId(target.dataset.roundId);
    }
  };

  if (rounds.length === 0) return null;

  return (
    <nav
      ref={railRef}
      className="turn-rail"
      data-dense={rounds.length > TURN_RAIL_VISIBLE || undefined}
      style={{ "--turn-rail-visible": String(TURN_RAIL_VISIBLE) } as CSSProperties}
      aria-label={t("app.turnRail")}
      onMouseLeave={() => setHoverId(null)}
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
        onWheel={(event) => {
          const { clientX, clientY } = event;
          requestAnimationFrame(() => hoverRoundAt(clientX, clientY));
        }}
      >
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
