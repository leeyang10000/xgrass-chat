import {
  addContextUsage,
  EMPTY_METRICS,
  hasContextUsage,
  metricsTotalTokens,
} from "./metrics.ts";
import type { ContextUsage } from "./metrics.ts";
import type { AssistantEntry, Entry } from "./types.ts";

let count = 0;

/** A process-local unique id for a rendered row or turn. */
export function uid(prefix: string): string {
  count += 1;
  return `${prefix}-${Date.now().toString(36)}-${count}`;
}

export function newAssistant(): AssistantEntry {
  return {
    kind: "assistant",
    id: uid("assistant"),
    steps: [],
    cards: [],
    text: "",
    live: true,
    startedAt: Date.now(),
    finalized: false,
    turnCount: 0,
  };
}

export function liveAssistantIndex(entries: Entry[]): number {
  for (let index = entries.length - 1; index >= 0; index -= 1) {
    const entry = entries[index];
    if (entry.kind === "assistant" && entry.live && !entry.finalized) return index;
  }
  return -1;
}

/** The newest assistant row, whether it is still streaming or already settled. */
export function latestAssistantIndex(entries: Entry[]): number {
  for (let index = entries.length - 1; index >= 0; index -= 1) {
    if (entries[index].kind === "assistant") return index;
  }
  return -1;
}

export function withLiveAssistant(
  entries: Entry[],
  mutate: (assistant: AssistantEntry) => AssistantEntry,
  create = true,
): Entry[] {
  const index = liveAssistantIndex(entries);
  if (index === -1) {
    if (!create) return entries;
    return [...entries, mutate(newAssistant())];
  }
  const next = [...entries];
  next[index] = mutate(next[index] as AssistantEntry);
  return next;
}

/**
 * Usage notes can arrive after `done` finalized the row, so `context` must
 * land on the newest assistant even when no live turn is left. Prefer the live
 * turn while one exists; otherwise mutate the last settled assistant. Unlike
 * `withLiveAssistant` this never opens a fresh turn for a late note.
 */
export function withLatestAssistant(
  entries: Entry[],
  mutate: (assistant: AssistantEntry) => AssistantEntry,
): Entry[] {
  const live = liveAssistantIndex(entries);
  const index = live !== -1 ? live : latestAssistantIndex(entries);
  if (index === -1) return entries;
  const next = [...entries];
  next[index] = mutate(next[index] as AssistantEntry);
  return next;
}

/** A row with real tokens is already accounted for (timing alone is not). */
function hasTokenTotal(assistant: AssistantEntry): boolean {
  if (!assistant.metrics) return false;
  return metricsTotalTokens(assistant.metrics) > 0;
}

/**
 * Fold a `context` usage note into one assistant. Live turns always
 * accumulate (one LLM call per note). A settled row that already has a token
 * total skips, so a `done` fallback and a late `context` cannot double-count
 * the same totals. A settled row with only timing still accepts late tokens.
 */
export function applyContextUsage(
  assistant: AssistantEntry,
  event: ContextUsage,
): AssistantEntry {
  if (!assistant.live && hasTokenTotal(assistant)) return assistant;
  return {
    ...assistant,
    metrics: addContextUsage(assistant.metrics, event),
  };
}

/**
 * `done` may carry the same totals as the per-call notes. Apply it whenever
 * the row has no token total yet, even for an all-zero usage, so provider,
 * TTFT and decode time survive. A `done` with no usage fields still stamps
 * empty metrics so the settled chip is never missing.
 */
export function applyDoneUsage(
  assistant: AssistantEntry,
  event: ContextUsage,
): AssistantEntry {
  if (hasTokenTotal(assistant)) return assistant;
  if (!hasContextUsage(event)) {
    return { ...assistant, metrics: assistant.metrics ?? EMPTY_METRICS };
  }
  return { ...assistant, metrics: addContextUsage(assistant.metrics, event) };
}
