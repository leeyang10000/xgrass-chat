import type { WorkspaceEntry, WorkspaceMention } from "./types";

/** The `@` token currently being typed, if the caret is inside one. */
export interface MentionQuery {
  /** Index of the leading `@`. */
  start: number;
  /** Caret position (exclusive end of the query). */
  end: number;
  /** Text after `@`, without the token itself. */
  query: string;
}

/** The token inserted into the draft for one selected entry. */
export function mentionToken(mention: WorkspaceMention): string {
  const path = mention.path.replace(/^\/+|\/+$/g, "");
  return mention.kind === "dir" ? `@${path}/` : `@${path}`;
}

function escapeRegExp(value: string): string {
  return value.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
}

/**
 * Match one mention token at a word boundary. Directories accept the token
 * with or without the trailing slash so a hand-edited slash still counts.
 */
function tokenPattern(mention: WorkspaceMention): RegExp {
  const base = escapeRegExp(mention.path.replace(/^\/+|\/+$/g, ""));
  const slash = mention.kind === "dir" ? "/?" : "";
  return new RegExp(
    `(^|\\s)@${base}${slash}(?=$|\\s|[.,;:!?)\\]])`,
    "g",
  );
}

function tidy(text: string): string {
  return text
    .replace(/[ \t]{2,}/g, " ")
    .replace(/[ \t]+$/gm, "")
    .replace(/\n{3,}/g, "\n\n")
    .trim();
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

/** Replace the active query with a selected entry's token plus a space. */
export function insertMention(
  draft: string,
  range: MentionQuery,
  entry: WorkspaceEntry,
): { text: string; caret: number } {
  const token = mentionToken(entry);
  const after = draft.slice(range.end);
  const needsSpace = after.length === 0 || !/^\s/.test(after);
  const text = `${draft.slice(0, range.start)}${token}${needsSpace ? " " : ""}${after}`;
  return { text, caret: range.start + token.length + (needsSpace ? 1 : 0) };
}

/** Keep only the tracked mentions whose token is still in the draft. */
export function pruneMentions(
  draft: string,
  mentions: WorkspaceMention[],
): WorkspaceMention[] {
  return mentions.filter((mention) => tokenPattern(mention).test(draft));
}

/** `true` when the draft still contains this mention's token. */
export function hasMention(draft: string, mention: WorkspaceMention): boolean {
  return tokenPattern(mention).test(draft);
}

/** Remove one mention token and normalize the whitespace it leaves behind. */
export function stripMention(draft: string, mention: WorkspaceMention): string {
  return tidy(draft.replace(tokenPattern(mention), "$1"));
}

/**
 * The text and references to send. Stale tracked references are dropped, but
 * the visible `@path` tokens stay in the prompt so the sentence keeps its
 * grammar; the backend appends the structured `[references]` section.
 */
export function extractDraft(
  draft: string,
  mentions: WorkspaceMention[],
): { text: string; mentions: WorkspaceMention[] } {
  return { text: draft.trim(), mentions: pruneMentions(draft, mentions) };
}

/**
 * Backspace deletes a whole mention token instead of one character. Returns
 * `null` when the caret is not touching a token.
 */
export function deleteMentionAt(
  draft: string,
  caret: number,
): { text: string; caret: number; token: string } | null {
  if (caret <= 0 || caret > draft.length) return null;
  let start = caret;
  while (start > 0 && !/\s/.test(draft[start - 1])) start -= 1;
  if (draft[start] !== "@") return null;
  let end = caret;
  while (end < draft.length && !/\s/.test(draft[end])) end += 1;
  if (end === start + 1) return null;

  const token = draft.slice(start, end);
  let removeStart = start;
  let removeEnd = end;
  if (removeEnd < draft.length && /\s/.test(draft[removeEnd])) {
    removeEnd += 1;
  } else if (removeStart > 0 && /\s/.test(draft[removeStart - 1])) {
    removeStart -= 1;
  }
  return {
    text: draft.slice(0, removeStart) + draft.slice(removeEnd),
    caret: removeStart,
    token,
  };
}
