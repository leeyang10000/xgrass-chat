import { addContextUsage, hasContextUsage, hasMetrics } from "./metrics.ts";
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

/**
 * Fold a `context` usage note into one assistant. Live turns always
 * accumulate (one LLM call per note). A settled row that already has
 * metrics skips, so a `done` fallback and a late `context` cannot
 * double-count the same totals.
 */
export function applyContextUsage(
  assistant: AssistantEntry,
  event: ContextUsage,
): AssistantEntry {
  if (!assistant.live && hasMetrics(assistant.metrics)) return assistant;
  return {
    ...assistant,
    metrics: addContextUsage(assistant.metrics, event),
  };
}

/**
 * `done` may carry the same totals as the per-call notes. Use them only
 * when the row still has nothing to show.
 */
export function applyDoneUsage(
  assistant: AssistantEntry,
  event: ContextUsage,
): AssistantEntry {
  if (hasMetrics(assistant.metrics) || !hasContextUsage(event)) return assistant;
  return { ...assistant, metrics: addContextUsage(assistant.metrics, event) };
}
