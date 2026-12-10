import type { Citation, HistoryTool } from "./types";

/** Source numbers carried by a `cite:1,3` link; `null` when the href is not a citation. */
export function citationIndices(href?: string): number[] | null {
  if (!href) return null;
  const match = /^cite:([\d,\s]+)$/i.exec(href.trim());
  if (!match) return null;
  const indices: number[] = [];
  for (const part of match[1].split(",")) {
    const value = Number(part.trim());
    if (Number.isFinite(value) && value > 0 && !indices.includes(value)) {
      indices.push(value);
    }
  }
  return indices.length > 0 ? indices : null;
}

/** Whether the reply already marks at least one claim with a citation link. */
export function hasCitationMarks(text: string): boolean {
  return /\]\(\s*cite:\s*\d/i.test(text);
}

/** Copy projection: drop the cite links and keep the claim text. */
export function stripCitationLinks(text: string): string {
  return text.replace(/\[([^\]\n]*)\]\(\s*cite:[\d,\s]+\)/gi, "$1");
}

/**
 * While streaming, a trailing half-written `(cite:` must read as plain text so
 * the parser does not swallow the incomplete link.
 */
export function sanitizeStreamingCitations(text: string, streaming: boolean): string {
  if (!streaming) return text;
  return text.replace(/\[([^\]]*)\]\(\s*cite:[\d,\s]*$/i, "$1");
}

/** Compare web sources without fragment or letter-case noise. */
export function citationUrlKey(url: string | undefined): string {
  if (!url) return "";
  const trimmed = url.trim();
  const hash = trimmed.indexOf("#");
  const withoutHash = hash >= 0 ? trimmed.slice(0, hash) : trimmed;
  return withoutHash.toLowerCase();
}

function asCitation(entry: unknown): Citation | null {
  if (!entry || typeof entry !== "object") return null;
  const value = entry as Record<string, unknown>;
  const index = Number(value.index);
  const url = typeof value.url === "string" ? value.url : "";
  const kind =
    typeof value.kind === "string" && value.kind
      ? value.kind
      : url
        ? "web"
        : "";
  if (!Number.isFinite(index) || index < 1 || !kind) return null;
  const text = (...keys: string[]) => {
    for (const key of keys) {
      const found = value[key];
      if (typeof found === "string") return found;
    }
    return undefined;
  };
  return {
    index,
    kind,
    title: text("title"),
    url: text("url"),
    snippet: text("snippet"),
    published: text("published"),
    host: text("host"),
  };
}

/** Citation entries carried by one tool result's `details`. */
export function citationsFromDetails(
  details: Record<string, unknown> | null | undefined,
): Citation[] {
  const raw = details?.citations;
  if (!Array.isArray(raw)) return [];
  const seen = new Set<number>();
  const items: Citation[] = [];
  for (const entry of raw) {
    const citation = asCitation(entry);
    if (!citation || seen.has(citation.index)) continue;
    seen.add(citation.index);
    items.push(citation);
  }
  return items.sort((left, right) => left.index - right.index);
}

/**
 * Append new sources to a turn's table. A repeated URL keeps the number it was
 * first given, so later tool results cannot renumber earlier citations.
 */
export function mergeCitations(current: Citation[], incoming: Citation[]): Citation[] {
  if (incoming.length === 0) return current;
  const byIndex = new Map(current.map((citation) => [citation.index, citation]));
  const urls = new Set(
    current.map((citation) => citationUrlKey(citation.url)).filter(Boolean),
  );
  const next = [...current];
  let changed = false;
  for (const citation of incoming) {
    if (byIndex.has(citation.index)) continue;
    const key = citationUrlKey(citation.url);
    if (key && urls.has(key)) continue;
    next.push(citation);
    byIndex.set(citation.index, citation);
    if (key) urls.add(key);
    changed = true;
  }
  next.sort((left, right) => left.index - right.index);
  return changed ? next : current;
}

/** Rebuild a turn's sources from stored `web_search` / `web_fetch` tool records. */
export function citationsFromTools(tools: readonly HistoryTool[]): Citation[] {
  let citations: Citation[] = [];
  for (const tool of tools) {
    citations = mergeCitations(citations, citationsFromDetails(tool.details));
  }
  return citations;
}

/** Host for a chip label, with the common `www.` prefix removed. */
export function citationHost(citation: Citation): string {
  const host = (citation.host || "").trim();
  if (host) return host.replace(/^www\./i, "");
  if (citation.url) {
    try {
      return new URL(citation.url).host.replace(/^www\./i, "");
    } catch {
      return citation.url;
    }
  }
  return citation.title || "";
}

/** Short chip label: the site for web sources. */
export function citationLabel(citation: Citation): string {
  return citationHost(citation) || citation.title || citation.url || "";
}

/** Popup title: the page title, falling back to the site. */
export function citationTitle(citation: Citation): string {
  return (citation.title || "").trim() || citationHost(citation);
}
