import type { Citation, HistoryTool } from "./types";
import { stripCitationMarkdown } from "./markdown/list-citations.ts";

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
  return stripCitationMarkdown(text);
}

/**
 * While streaming, a trailing half-written `(cite:` must read as plain text so
 * the parser does not swallow the incomplete link.
 */
export function sanitizeStreamingCitations(text: string, streaming: boolean): string {
  if (!streaming) return text;
  return text.replace(/\[([^\]\n]*)\]\(\s*cite:[^)\s]*$/gi, "$1");
}

/** Compare web sources without fragment or letter-case noise. */
export function citationUrlKey(url: string | undefined): string {
  if (!url) return "";
  const trimmed = url.trim();
  const hash = trimmed.indexOf("#");
  const withoutHash = hash >= 0 ? trimmed.slice(0, hash) : trimmed;
  return withoutHash.toLowerCase();
}

/**
 * Identity of one source within a turn: a KB page by document and page, a web
 * page by URL. Empty means the entry carries no usable identity.
 */
export function citationKey(citation: Citation): string {
  if (citation.kind === "kb") {
    const document = (citation.docId || citation.filename || "").trim();
    if (!document) return "";
    return `kb:${document}:${citation.pageNo ?? 0}`;
  }
  return citationUrlKey(citation.url);
}

/** One worker delivery's task-scoped source snapshot. */
export interface CitationTaskScope {
  taskId: number;
  citations?: readonly Citation[];
}

export interface CitationAnswerInput {
  /** Legacy or direct turn catalogue, used when no task report supplies sources. */
  citations?: readonly Citation[];
  /** Task reports attached to this answer; each keeps its own task-local numbering. */
  taskReports?: readonly CitationTaskScope[];
}

export interface CitationAnswerScope {
  /** Deduplicated sources indexed by their displayed number. */
  citations: Citation[];
  /** Citation identity -> displayed number. */
  numberByKey: Map<string, number>;
  /** Displayed number -> source. */
  byNumber: Map<number, Citation>;
  /** Task id -> task-local index -> displayed number. */
  taskIndex: Map<number, Map<number, number>>;
  /** Legacy unscoped index -> displayed number, only when unambiguous. */
  legacyIndex: Map<number, number>;
  /** Every deduplicated web source, sorted by displayed number. */
  web: Citation[];
  /** Every deduplicated knowledge-base page, sorted by displayed number. */
  kb: Citation[];
  resolveTask(taskId: number, index: number): number | null;
  resolveLegacy(index: number): number | null;
}

function mergeCitationFields(base: Citation, incoming: Citation): Citation {
  const fill = (current?: string, next?: string) =>
    (current || "").trim() ? current : (next || "").trim() ? next : current;
  const merged: Citation = {
    ...base,
    title: fill(base.title, incoming.title),
    url: fill(base.url, incoming.url),
    snippet: fill(base.snippet, incoming.snippet),
    published: fill(base.published, incoming.published),
    host: fill(base.host, incoming.host),
    siteName: fill(base.siteName, incoming.siteName),
    image: fill(base.image, incoming.image),
    filename: fill(base.filename, incoming.filename),
    docId: fill(base.docId, incoming.docId),
    pageNo: base.pageNo ?? incoming.pageNo,
    titlePath:
      base.titlePath && base.titlePath.length > 0
        ? base.titlePath
        : incoming.titlePath,
  };
  return merged;
}

interface AnswerSourceRecord {
  key: string;
  citation: Citation;
  aliases: Array<{ taskId?: number; index: number }>;
  display?: number;
}

/**
 * Build one answer's shared web/KB numbering from its task reports.
 *
 * A single task keeps its original numbers. With multiple tasks, sources are
 * ordered by task id and original index; the first source for a number keeps
 * it, and later conflicting sources receive fresh numbers after the largest
 * original number. Report arrival order therefore cannot change the mapping.
 * Repeated sources keep every old number as an alias so legacy markers remain
 * resolvable. Legacy unscoped markers resolve only when every owning task
 * agrees on the same source.
 */
export function buildAnswerCitations(
  input: CitationAnswerInput,
): CitationAnswerScope {
  const reports = new Map<number, Citation[]>();
  for (const report of input.taskReports ?? []) {
    if (!Number.isFinite(report.taskId) || !report.citations?.length) continue;
    const list = reports.get(report.taskId) ?? [];
    list.push(...report.citations);
    reports.set(report.taskId, list);
  }
  const scopes: Array<{ taskId?: number; citations: readonly Citation[] }> = [];
  for (const taskId of [...reports.keys()].sort((left, right) => left - right)) {
    const citations = [...(reports.get(taskId) ?? [])].sort(
      (left, right) => left.index - right.index,
    );
    scopes.push({ taskId, citations });
  }
  if (scopes.length === 0 && input.citations && input.citations.length > 0) {
    scopes.push({
      citations: [...input.citations].sort((left, right) => left.index - right.index),
    });
  }

  const records: AnswerSourceRecord[] = [];
  const byKey = new Map<string, AnswerSourceRecord>();
  let sequence = 0;
  for (const scope of scopes) {
    for (const citation of scope.citations) {
      if (!Number.isFinite(citation.index) || citation.index < 1) continue;
      const key =
        citationKey(citation) ||
        `#${scope.taskId ?? "legacy"}:${sequence++}:${citation.index}`;
      const alias = { taskId: scope.taskId, index: citation.index };
      const existing = byKey.get(key);
      if (existing) {
        existing.aliases.push(alias);
        existing.citation = mergeCitationFields(existing.citation, citation);
      } else {
        const record: AnswerSourceRecord = {
          key,
          citation: { ...citation },
          aliases: [alias],
        };
        byKey.set(key, record);
        records.push(record);
      }
    }
  }

  const used = new Set<number>();
  const pending: AnswerSourceRecord[] = [];
  let maxOriginal = 0;
  for (const record of records) {
    const original = record.citation.index;
    maxOriginal = Math.max(maxOriginal, original);
    if (!used.has(original)) {
      used.add(original);
      record.display = original;
    } else {
      pending.push(record);
    }
  }
  let next = maxOriginal + 1;
  for (const record of pending) {
    while (used.has(next)) next += 1;
    record.display = next;
    used.add(next);
    next += 1;
  }

  const ordered = [...records].sort(
    (left, right) => (left.display ?? 0) - (right.display ?? 0),
  );
  const citations: Citation[] = [];
  const numberByKey = new Map<string, number>();
  const byNumber = new Map<number, Citation>();
  const taskIndex = new Map<number, Map<number, number>>();
  const legacyCandidates = new Map<number, Set<number>>();
  for (const record of ordered) {
    const display = record.display ?? record.citation.index;
    const citation: Citation = { ...record.citation, index: display };
    citations.push(citation);
    if (!record.key.startsWith("#")) numberByKey.set(record.key, display);
    else numberByKey.set(record.key, display);
    byNumber.set(display, citation);
    for (const alias of record.aliases) {
      if (alias.taskId !== undefined) {
        const map = taskIndex.get(alias.taskId) ?? new Map<number, number>();
        map.set(alias.index, display);
        taskIndex.set(alias.taskId, map);
      }
      const candidates = legacyCandidates.get(alias.index) ?? new Set<number>();
      candidates.add(display);
      legacyCandidates.set(alias.index, candidates);
    }
  }
  const legacyIndex = new Map<number, number>();
  for (const [index, candidates] of legacyCandidates) {
    if (candidates.size === 1) legacyIndex.set(index, [...candidates][0]);
  }
  const web = citations.filter((citation) => citation.kind !== "kb");
  const kb = citations.filter((citation) => citation.kind === "kb");
  return {
    citations,
    numberByKey,
    byNumber,
    taskIndex,
    legacyIndex,
    web,
    kb,
    resolveTask(taskId, index) {
      return taskIndex.get(taskId)?.get(index) ?? null;
    },
    resolveLegacy(index) {
      return legacyIndex.get(index) ?? null;
    },
  };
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
  const pageNo = Number(value.pageNo);
  const titlePath = Array.isArray(value.titlePath)
    ? value.titlePath
        .filter((item): item is string => typeof item === "string")
        .map((item) => item.trim())
        .filter(Boolean)
    : undefined;
  return {
    index,
    kind,
    title: text("title"),
    url: text("url"),
    snippet: text("snippet"),
    published: text("published"),
    host: text("host"),
    siteName: text("siteName"),
    image: text("image"),
    filename: text("filename"),
    docId: text("docId"),
    pageNo: Number.isFinite(pageNo) && pageNo > 0 ? pageNo : undefined,
    titlePath,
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

/** Fill fields a search result left empty with what a later fetch found. */
function fillMetadata(base: Citation, incoming: Citation): Citation {
  const fill = (current?: string, next?: string) => {
    if ((current || "").trim()) return current;
    return (next || "").trim() ? next : current;
  };
  const title = fill(base.title, incoming.title);
  const snippet = fill(base.snippet, incoming.snippet);
  const image = fill(base.image, incoming.image);
  const siteName = fill(base.siteName, incoming.siteName);
  if (
    title === base.title &&
    snippet === base.snippet &&
    image === base.image &&
    siteName === base.siteName
  ) {
    return base;
  }
  return { ...base, title, snippet, image, siteName };
}

/**
 * Append new sources to a turn's table. A repeated source keeps the number it
 * was first given, so later tool results cannot renumber earlier citations; a
 * later fetch still fills metadata the first result did not carry.
 */
export function mergeCitations(current: Citation[], incoming: Citation[]): Citation[] {
  if (incoming.length === 0) return current;
  const byIndex = new Map(current.map((citation) => [citation.index, citation]));
  const byKey = new Map(
    current
      .map((citation) => [citationKey(citation), citation] as const)
      .filter(([key]) => Boolean(key)),
  );
  const next = [...current];
  let changed = false;
  for (const citation of incoming) {
    const key = citationKey(citation);
    const existing = byIndex.get(citation.index) ?? (key ? byKey.get(key) : undefined);
    if (existing) {
      const filled = fillMetadata(existing, citation);
      if (filled !== existing) {
        const position = next.indexOf(existing);
        if (position >= 0) next[position] = filled;
        byIndex.set(filled.index, filled);
        const existingKey = citationKey(filled);
        if (existingKey) byKey.set(existingKey, filled);
        changed = true;
      }
      continue;
    }
    next.push(citation);
    byIndex.set(citation.index, citation);
    if (key) byKey.set(key, citation);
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
  if (citation.kind === "kb") return "";
  const host = (citation.host || "").trim();
  if (host) return host.replace(/^www\./i, "");
  const fromUrl = hostFromUrl(citation.url || "");
  if (fromUrl) return fromUrl;
  const title = (citation.title || "").trim();
  if (!title) return "";
  const fromTitle = isUrlLike(title) ? hostFromUrl(title) : undefined;
  return fromTitle ?? (isUrlLike(title) ? "" : title);
}

/** Short chip label: the KB filename, otherwise the site name then host. */
export function citationLabel(citation: Citation): string {
  if (citation.kind === "kb") {
    return (citation.filename || citation.title || "").trim();
  }
  const siteName = (citation.siteName || "").trim();
  return siteName || citationHost(citation);
}

function originFromCitation(citation: Citation): string {
  const url = (citation.url || "").trim();
  if (!url) return "";
  try {
    const absolute = isUrlLike(url) ? url : `https://${url}`;
    const parsed = new URL(absolute);
    if (parsed.protocol !== "http:" && parsed.protocol !== "https:") return "";
    return parsed.origin;
  } catch {
    return "";
  }
}

/**
 * Favicon URLs for a web source, site origin first then public resolvers.
 * Empty for knowledge-base pages; the chip falls back to a document icon.
 */
export function citationFaviconSrcs(citation: Citation): string[] {
  if (citation.kind === "kb") return [];
  const srcs: string[] = [];
  const seen = new Set<string>();
  const push = (src: string) => {
    if (!src || seen.has(src)) return;
    seen.add(src);
    srcs.push(src);
  };
  const origin = originFromCitation(citation);
  if (origin) push(`${origin}/favicon.ico`);
  const host = citationHost(citation);
  if (host) {
    push(`https://${host}/favicon.ico`);
    push(
      `https://www.google.com/s2/favicons?sz=64&domain=${encodeURIComponent(host)}`,
    );
    push(`https://icons.duckduckgo.com/ip3/${encodeURIComponent(host)}.ico`);
  }
  return srcs;
}

/** Distinct site/KB marks on the source-entry chip; four is the visual cap. */
export const CITATION_ICON_STACK = 4;

export function citationIconStack(
  citations: readonly Citation[],
  limit = CITATION_ICON_STACK,
): Citation[] {
  if (limit <= 0) return [];
  return groupCitationsByHost(citations)
    .slice(0, limit)
    .map((group) => group[0]);
}

/** Group sources so one chip stands for each site or KB document. */
export function groupCitationsByHost(citations: readonly Citation[]): Citation[][] {
  const groups: Citation[][] = [];
  const byKey = new Map<string, Citation[]>();
  for (const citation of citations) {
    const key =
      citation.kind === "kb"
        ? `kb:${String(
            citation.docId || citation.filename || citation.index,
          ).toLowerCase()}`
        : `web:${citationHost(citation).toLowerCase()}`;
    const existing = byKey.get(key);
    if (existing) {
      existing.push(citation);
      continue;
    }
    const group = [citation];
    byKey.set(key, group);
    groups.push(group);
  }
  return groups;
}

/** Popup title: the section leaf for a KB page, else the page title or host. */
export function citationTitle(citation: Citation): string {
  if (citation.kind === "kb") {
    const leaf = [...(citation.titlePath ?? [])]
      .reverse()
      .map((part) => part.trim())
      .find(Boolean);
    if (leaf) return leaf;
    const title = (citation.title || "").trim();
    if (title && !isUrlLike(title)) return title;
    return (citation.filename || "").trim();
  }
  const title = (citation.title || "").trim();
  if (title && !isUrlLike(title)) return title;
  return citationHost(citation);
}

const MIN_SNIPPET_MATCH = 6;

function escapeRegExp(value: string): string {
  return value.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
}

/**
 * Find the first run of page text that matches a citation snippet. Snippets
 * collapse whitespace and may carry ellipses, so try each segment with its
 * whitespace treated as a flexible run before falling back to a short head.
 */
export function snippetRange(
  text: string,
  snippet: string | undefined,
): { start: number; end: number } | null {
  const raw = (snippet ?? "").trim();
  if (!raw || !text) return null;
  const segments = raw
    .split(/[…\u2026]+/)
    .map((segment) => segment.trim())
    .filter((segment) => segment.length >= MIN_SNIPPET_MATCH);
  for (const segment of segments) {
    const candidates = [segment, segment.slice(0, 80), segment.slice(0, 40)];
    for (const candidate of candidates) {
      if (candidate.length < MIN_SNIPPET_MATCH) continue;
      const pattern = candidate
        .split(/\s+/)
        .filter(Boolean)
        .map(escapeRegExp)
        .join("\\s+");
      try {
        const match = new RegExp(pattern).exec(text);
        if (match) return { start: match.index, end: match.index + match[0].length };
      } catch {
        // An unusable pattern just falls through to the next candidate.
      }
    }
  }
  return null;
}
