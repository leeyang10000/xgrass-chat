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

/** Two compact flyout rows of slack before fetching an older history page. */
export const FLYOUT_OLDER_SLACK = 44;

/**
 * Whether the turn-rail flyout should request an older history page.
 * A list that still fits in the cap cannot be scrolled to reveal more, so
 * hovering it is enough to keep loading until it overflows or history ends.
 */
export function flyoutNeedsOlder(node: {
  scrollTop: number;
  scrollHeight: number;
  clientHeight: number;
}): boolean {
  if (node.scrollHeight <= node.clientHeight + 1) return true;
  return node.scrollTop < FLYOUT_OLDER_SLACK;
}

const BOTTOM_SLACK = 4;

function transcriptAtBottom(root: HTMLElement): boolean {
  return root.scrollHeight - root.scrollTop - root.clientHeight <= BOTTOM_SLACK;
}

/** The round whose user row sits at or above the viewport probe line. */
export function activeTranscriptRound(
  root: HTMLElement,
  rounds: TranscriptRound[],
): string | null {
  if (rounds.length === 0) return null;
  // Stick to the latest round once the transcript is pinned at the end;
  // the last prompt may still sit above the probe while its reply fills
  // the viewport.
  if (transcriptAtBottom(root)) return rounds[rounds.length - 1].id;
  const probe = root.getBoundingClientRect().top + 48;
  let active = rounds[0].id;
  for (const round of rounds) {
    const node = root.querySelector(`[data-entry-id="${cssEscape(round.id)}"]`);
    if (!node || typeof (node as HTMLElement).getBoundingClientRect !== "function") {
      continue;
    }
    if ((node as HTMLElement).getBoundingClientRect().top <= probe + 8) {
      active = round.id;
    }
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
