/** Markdown blockquote encoding and decoding for quoted chat text. */

/** Project selected visible text as a Markdown blockquote: one `> ` per line. */
export function formatQuoteText(text: string): string {
  return text
    .replace(/\r\n?/gu, "\n")
    .split("\n")
    .map((line) => `> ${line}`)
    .join("\n");
}

/** Remove one blockquote marker from each quoted line. */
export function quoteTextOf(text: string): string {
  return text.replace(/\r\n?/gu, "\n").replace(/^ {0,3}>[ \t]?/gmu, "");
}

/** One blockquote span in original UTF-16 text, excluding its trailing line break. */
export interface MessageQuoteRange {
  readonly start: number;
  readonly end: number;
}

/**
 * Recognize consecutive explicitly marked Markdown blockquote lines.
 * Inline greater-than signs remain ordinary text.
 */
export function messageQuoteRanges(text: string): readonly MessageQuoteRange[] {
  const ranges: MessageQuoteRange[] = [];
  for (const match of text.matchAll(
    /^ {0,3}>[^\r\n]*(?:\r?\n {0,3}>[^\r\n]*)*/gmu,
  )) {
    if (quoteTextOf(match[0]).trim() !== "") {
      ranges.push({
        start: match.index ?? 0,
        end: (match.index ?? 0) + match[0].length,
      });
    }
  }
  return ranges;
}

/** A sent user message split into its leading quotes and remaining body. */
export interface QuotedMessage {
  quotes: string[];
  body: string;
}

/** Prepend quote blocks to a draft body for the existing `text` wire field. */
export function formatBodyWithQuotes(
  quotes: readonly string[],
  body: string,
): string {
  const blocks = quotes
    .filter((quote) => quote.trim() !== "")
    .map(formatQuoteText);
  if (blocks.length === 0) return body;
  const prefix = blocks.join("\n\n");
  return body.trim() !== "" ? `${prefix}\n\n${body}` : prefix;
}

/**
 * Split leading `> ` blockquote runs from the user's message body. Only quote
 * runs at the start of the message are decoded, so later `>` lines stay text.
 */
export function parseQuotedMessage(text: string): QuotedMessage {
  const normalized = text.replace(/\r\n?/gu, "\n");
  const ranges = messageQuoteRanges(normalized);
  if (ranges.length === 0) return { quotes: [], body: text };
  const quotes: string[] = [];
  let cursor = 0;
  for (const range of ranges) {
    // Anything other than blank lines before the next run ends the prefix.
    if (normalized.slice(cursor, range.start).trim() !== "") break;
    quotes.push(quoteTextOf(normalized.slice(range.start, range.end)));
    cursor = range.end;
  }
  if (quotes.length === 0) return { quotes: [], body: text };
  const body = normalized.slice(cursor).replace(/^\n+/u, "");
  return { quotes, body };
}
