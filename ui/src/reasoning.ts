/** Collapsed-preview helpers for assistant reasoning, mirroring the harness. */

/** First line of a settled reasoning block, trimmed at the line break only. */
export function firstLine(text: string): string {
  const newline = text.indexOf("\n");
  return newline === -1 ? text : text.slice(0, newline);
}

/**
 * Last non-empty line of a streaming block.
 *
 * The live preview follows what is being written now, not the last completed
 * paragraph, so a half-written sentence becomes visible immediately. A lone
 * carriage return counts as a break so terminal progress lines expose their
 * newest segment.
 */
export function lastLine(text: string): string {
  const lines = text.split(/\r\n|\r|\n/);
  for (let index = lines.length - 1; index >= 0; index -= 1) {
    const line = lines[index].trim();
    if (line !== "") return line;
  }
  return "";
}
