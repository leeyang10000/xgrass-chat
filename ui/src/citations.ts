import type { Citation, HistoryTool } from "./types";

/** Parse one comma-separated source-number list, dropping junk and repeats. */
function parseCitationNumbers(value: string): number[] | null {
  const indices: number[] = [];
  for (const part of value.split(",")) {
    const number = Number(part.trim());
    if (Number.isFinite(number) && number > 0 && !indices.includes(number)) {
      indices.push(number);
    }
  }
  return indices.length > 0 ? indices : null;
}

/** Source numbers carried by a `cite:1,3` link; `null` when the href is not a citation. */
export function citationIndices(href?: string): number[] | null {
  if (!href) return null;
  const match = /^cite:([\d,\s]+)$/i.exec(href.trim());
  return match ? parseCitationNumbers(match[1]) : null;
}

/** Source numbers written as a bare `1` / `1,3` label instead of a `cite:` link. */
export function citationNumberIndices(label?: string): number[] | null {
  if (!label) return null;
  const match = /^[\d,\s]+$/.exec(label.trim());
  return match ? parseCitationNumbers(match[0]) : null;
}

function knownCitationIndices(
  label: string,
  citations: readonly Citation[],
): number[] | null {
  const indices = citationNumberIndices(label);
  if (indices === null) return null;
  const known = indices.filter((index) =>
    citations.some((citation) => citation.index === index),
  );
  return known.length > 0 ? known : null;
}

/** One run of plain text, or a citation mark with optional full-reference label. */
export type CitationTextPart =
  | { kind: "text"; value: string }
  | { kind: "cite"; indices: number[]; label?: string };

/**
 * Split literal `[1]` / `[CoinGecko][1]` marks out of a text node. The parser
 * leaves unmatched references as text, so chips have to be found here.
 * `arr[1]` stays literal; only numbers in `citations` become chips.
 */
export function splitCitationText(
  text: string,
  citations: readonly Citation[],
): CitationTextPart[] {
  if (!text || citations.length === 0) return [{ kind: "text", value: text }];
  const pattern =
    /\[([^\]\n]+)\]\[(\d+(?:\s*,\s*\d+)*)\]|\[(\d+(?:\s*,\s*\d+)*)\](?!\()/g;
  const parts: CitationTextPart[] = [];
  let cursor = 0;
  let match: RegExpExecArray | null;
  while ((match = pattern.exec(text)) !== null) {
    const fullLabel = match[1];
    const numbers = fullLabel !== undefined ? match[2] : match[3];
    const indices = numbers ? knownCitationIndices(numbers, citations) : null;
    const bare = fullLabel === undefined;
    if (bare && match.index > 0 && /[A-Za-z0-9_]/.test(text[match.index - 1] ?? "")) {
      continue;
    }
    if (indices === null) continue;
    if (match.index > cursor) {
      parts.push({ kind: "text", value: text.slice(cursor, match.index) });
    }
    parts.push(
      bare ? { kind: "cite", indices } : { kind: "cite", indices, label: fullLabel },
    );
    cursor = match.index + match[0].length;
  }
  if (cursor < text.length) {
    parts.push({ kind: "text", value: text.slice(cursor) });
  }
  return parts.length > 0 ? parts : [{ kind: "text", value: text }];
}

/**
 * Copy projection: keep the claim text, drop `cite:` links and any standalone
 * `[1]` / `[1,3]` markers. A normal `[text](url)` link is left alone.
 */
export function stripCitationLinks(text: string): string {
  return text
    .replace(/\[([^\]\n]+)\]\[(\d+(?:\s*,\s*\d+)*)\]/g, "$1")
    .replace(/\[([^\]\n]*)\]\(\s*cite:[\d,\s]+\)/gi, "$1")
    .replace(/\[(\d+(?:\s*,\s*\d+)*)\](?!\()/g, "");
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

/** A stored title that is really a destination, never chip text. */
function isUrlLike(value: string): boolean {
  return /^(?:https?:\/\/|www\.)/i.test(value.trim());
}

function hostFromUrl(url: string): string | undefined {
  const trimmed = url.trim();
  if (!trimmed) return undefined;
  try {
    const absolute = isUrlLike(trimmed) ? trimmed : `https://${trimmed}`;
    return new URL(absolute).host.replace(/^www\./i, "");
  } catch {
    return undefined;
  }
}

/** Host for a chip label, with the common `www.` prefix removed. */
export function citationHost(citation: Citation): string {
  const host = (citation.host || "").trim();
  if (host) return host.replace(/^www\./i, "");
  const fromUrl = hostFromUrl(citation.url || "");
  if (fromUrl) return fromUrl;
  const title = (citation.title || "").trim();
  if (!title) return "";
  const fromTitle = isUrlLike(title) ? hostFromUrl(title) : undefined;
  return fromTitle ?? (isUrlLike(title) ? "" : title);
}

/** Short chip label: always the site host, never a full URL. */
export function citationLabel(citation: Citation): string {
  return citationHost(citation);
}

/** Group sources by host so one chip stands for each site. */
export function groupCitationsByHost(citations: readonly Citation[]): Citation[][] {
  const groups: Citation[][] = [];
  const byHost = new Map<string, Citation[]>();
  for (const citation of citations) {
    const host = citationHost(citation);
    const key = host ? host.toLowerCase() : `#${citation.index}`;
    const existing = byHost.get(key);
    if (existing) {
      existing.push(citation);
      continue;
    }
    const group = [citation];
    byHost.set(key, group);
    groups.push(group);
  }
  return groups;
}

/** Popup title: the page title unless it is a URL, otherwise the site host. */
export function citationTitle(citation: Citation): string {
  const title = (citation.title || "").trim();
  if (title && !isUrlLike(title)) return title;
  return citationHost(citation);
}
