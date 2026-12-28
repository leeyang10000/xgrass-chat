import { useEffect, useMemo, useState, type RefObject } from "react";
import {
  activeTranscriptRound,
  transcriptRoundMarkers,
} from "../lib/transcriptRounds";
import { useLocale } from "../lib/locale";
import type { Entry } from "../types";

/**
 * Codex-style round ticks on the right of a transcript. Each tick is one user
 * prompt; click jumps that row to the top of the scrollport.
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
  const rounds = useMemo(() => transcriptRoundMarkers(entries), [entries]);
  const [activeId, setActiveId] = useState<string | null>(
    rounds[rounds.length - 1]?.id ?? null,
  );

  useEffect(() => {
    const root = scrollRef.current;
    if (!root || rounds.length === 0) return;
    const sync = () => setActiveId(activeTranscriptRound(root, rounds));
    sync();
    root.addEventListener("scroll", sync, { passive: true });
    return () => root.removeEventListener("scroll", sync);
  }, [rounds, scrollRef]);

  if (rounds.length === 0) return null;

  return (
    <nav className="turn-rail" aria-label={t("app.turnRail")}>
      {rounds.map((round, index) => {
        const label = round.label || t("app.turnRailUntitled", { index: index + 1 });
        const current = round.id === activeId;
        return (
          <button
            key={round.id}
            type="button"
            className="turn-rail-tick"
            aria-label={t("app.turnRailJump", { label })}
            aria-current={current ? "true" : undefined}
            title={label}
            onClick={() => onJump(round.id)}
          />
        );
      })}
    </nav>
  );
}
