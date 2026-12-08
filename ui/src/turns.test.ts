import test from "node:test";
import assert from "node:assert/strict";
import { addContextUsage, hasMetrics } from "./metrics.ts";
import {
  applyContextUsage,
  applyDoneUsage,
  newAssistant,
  withLatestAssistant,
} from "./turns.ts";
import type { AssistantEntry, Entry } from "./types";

const usage = {
  input_tokens: 16274,
  output_tokens: 302,
  first_token_ms: 198,
  decode_ms: 1970,
};

function assistantAt(entries: Entry[], index: number): AssistantEntry {
  const entry = entries[index];
  assert.equal(entry.kind, "assistant");
  return entry as AssistantEntry;
}

test("usage that lands after done still reaches the settled turn", () => {
  const settled = { ...newAssistant(), live: false, finalized: true };
  const next = withLatestAssistant([settled], (assistant) =>
    applyContextUsage(assistant, usage),
  );

  assert.equal(next.length, 1);
  const assistant = assistantAt(next, 0);
  assert.deepEqual(assistant.metrics, {
    inputTokens: 16274,
    outputTokens: 302,
    cacheReadTokens: 0,
    cacheWriteTokens: 0,
    totalTokens: 16576,
    firstTokenMs: 198,
    decodeMs: 1970,
  });
  assert.equal(hasMetrics(assistant.metrics), true);
  assert.equal(assistant.metrics?.firstTokenMs, 198);
});

test("a late note never opens a new turn", () => {
  const next = withLatestAssistant([], (assistant) => assistant);
  assert.deepEqual(next, []);
});

test("the live turn wins while one exists", () => {
  const settled = { ...newAssistant(), live: false, finalized: true };
  const live = newAssistant();
  const next = withLatestAssistant([settled, live], (assistant) =>
    applyContextUsage(assistant, usage),
  );

  assert.equal(next.length, 2);
  assert.equal(assistantAt(next, 0).metrics, undefined);
  assert.equal(hasMetrics(assistantAt(next, 1).metrics), true);
});

test("a late context still fills a settled turn that has no metrics", () => {
  const settled = { ...newAssistant(), live: false, finalized: true };
  const next = withLatestAssistant([settled], (assistant) =>
    applyContextUsage(assistant, usage),
  );
  assert.equal(hasMetrics(assistantAt(next, 0).metrics), true);
});

test("a settled row with metrics ignores a duplicate context note", () => {
  const settled = {
    ...newAssistant(),
    live: false,
    finalized: true,
    metrics: addContextUsage(undefined, usage),
  };
  const next = withLatestAssistant([settled], (assistant) =>
    applyContextUsage(assistant, usage),
  );
  assert.deepEqual(assistantAt(next, 0).metrics, settled.metrics);
});

test("a live turn still accumulates a second context note", () => {
  const live = applyContextUsage(newAssistant(), {
    input_tokens: 100,
    output_tokens: 20,
    first_token_ms: 150,
    decode_ms: 400,
  });
  const next = applyContextUsage(live, {
    input_tokens: 200,
    output_tokens: 30,
    first_token_ms: 90,
    decode_ms: 600,
  });
  assert.deepEqual(next.metrics, {
    inputTokens: 300,
    outputTokens: 50,
    cacheReadTokens: 0,
    cacheWriteTokens: 0,
    totalTokens: 350,
    firstTokenMs: 150,
    decodeMs: 1000,
  });
});

test("done usage fills only when the turn still has no metrics", () => {
  const empty = { ...newAssistant(), live: false, finalized: true };
  const filled = applyDoneUsage(empty, usage);
  assert.equal(hasMetrics(filled.metrics), true);

  const already = applyDoneUsage(filled, {
    input_tokens: 1,
    output_tokens: 1,
    first_token_ms: 10,
    decode_ms: 10,
  });
  assert.deepEqual(already.metrics, filled.metrics);
});
