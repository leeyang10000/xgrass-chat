import type { WorkspaceMention } from "./types";

/** The `@` token currently being typed, if the caret is inside one. */
export interface MentionQuery {
  /** Index of the leading `@`. */
  start: number;
  /** Caret position (exclusive end of the query). */
  end: number;
  /** Text after `@`, without the token itself. */
  query: string;
}

/**
 * The token start range when the caret sits in an `@path` fragment. A token
 * must start at the beginning of the draft or after whitespace, so `a@b.com`
 * never opens the menu.
 */
export function mentionQuery(draft: string, caret: number): MentionQuery | null {
  if (caret <= 0 || caret > draft.length) return null;
  let start = caret;
  while (start > 0 && !/\s/.test(draft[start - 1])) start -= 1;
  if (draft[start] !== "@") return null;
  if (start > 0 && !/\s/.test(draft[start - 1])) return null;
  let end = caret;
  while (end < draft.length && !/\s/.test(draft[end])) end += 1;
  return { start, end, query: draft.slice(start + 1, caret) };
}

/**
 * Remove the active `@query` fragment before the pick becomes a chip. The
 * chip carries the reference, so the draft never keeps an `@path` token.
 */
export function stripMentionQuery(
  draft: string,
  range: MentionQuery,
): { text: string; caret: number } {
  const before = draft.slice(0, range.start);
  const after = draft.slice(range.end);
  let text = before + after;
  let caret = range.start;
  if (/\s$/.test(before) && /^\s/.test(after)) {
    // The fragment sat between two words: collapse the double space.
    text = before.slice(0, -1) + after;
    caret = range.start - 1;
  } else if (!before) {
    text = after.replace(/^\s+/, "");
    caret = 0;
  } else if (!after) {
    text = before.replace(/\s+$/, "");
    caret = text.length;
  }
  return { text, caret };
}

/**
 * The text and references to send. Reference chips are the source of truth:
 * the draft carries only the prompt, and every tracked chip is sent.
 */
export function extractDraft(
  draft: string,
  mentions: WorkspaceMention[],
): { text: string; mentions: WorkspaceMention[] } {
  return { text: draft.trim(), mentions };
}
