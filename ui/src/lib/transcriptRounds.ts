import type { Entry } from "../types";

export interface TranscriptRound {
  id: string;
  label: string;
}

/** One jump target per user prompt: Codex-style conversation rounds. */
export function transcriptRoundMarkers(entries: Entry[]): TranscriptRound[] {
  const rounds: TranscriptRound[] = [];
  for (const entry of entries) {
    if (entry.kind !== "user") continue;
    const label = entry.text.replace(/\s+/g, " ").trim();
    rounds.push({ id: entry.id, label });
  }
  return rounds;
}

/** Visible label rows in the hover flyout; extra rounds scroll inside. */
export const TURN_RAIL_VISIBLE = 10;

/** The round whose user row sits at or above the viewport probe line. */
export function activeTranscriptRound(
  root: HTMLElement,
  rounds: TranscriptRound[],
): string | null {
  if (rounds.length === 0) return null;
  const probe = root.getBoundingClientRect().top + 48;
  let active = rounds[0].id;
  for (const round of rounds) {
    const node = root.querySelector(`[data-entry-id="${cssEscape(round.id)}"]`);
    if (!(node instanceof HTMLElement)) continue;
    if (node.getBoundingClientRect().top <= probe + 8) active = round.id;
    else break;
  }
  return active;
}

export function cssEscape(value: string): string {
  if (typeof CSS !== "undefined" && typeof CSS.escape === "function") {
    return CSS.escape(value);
  }
  return value.replace(/["\\]/g, "\\$&");
}
