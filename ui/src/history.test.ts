import test from "node:test";
import assert from "node:assert/strict";
import { historyToEntries } from "./history.ts";
import type { HistoryItem, HistoryPayload } from "./types";

function assistant(overrides: Partial<Extract<HistoryItem, { role: "assistant" }>>) {
  return {
    role: "assistant" as const,
    text: "",
    thinking: "",
    timestamp: 1,
    tools: [],
    stopReason: "stop",
    ...overrides,
  };
}

function payload(messages: HistoryItem[]): HistoryPayload {
  return { messages, schedules: [] };
}

test("consecutive stored messages keep their process and reply order", () => {
  const { entries } = historyToEntries(
    payload([
      assistant({
        thinking: "先看",
        tools: [
          {
            id: "read-1",
            name: "read",
            args: { path: "a" },
            content: "done",
          },
        ],
        text: "第一段",
      }),
      assistant({
        thinking: "再看",
        tools: [
          {
            id: "read-2",
            name: "read",
            args: { path: "b" },
            content: "done",
          },
        ],
        text: "第二段",
        usage: {
          inputTokens: 10,
          outputTokens: 5,
          totalTokens: 15,
        },
      }),
    ]),
  );

  assert.equal(entries.length, 1);
  const entry = entries[0];
  assert.equal(entry.kind, "assistant");
  if (entry.kind !== "assistant") return;
  assert.deepEqual(
    entry.blocks.map((block) => block.kind),
    ["process", "text", "process", "text"],
  );
  assert.deepEqual(
    entry.blocks.map((block) =>
      block.kind === "text" ? block.text : block.steps.length,
    ),
    [2, "第一段", 2, "第二段"],
  );
  assert.equal(entry.metrics?.inputTokens, 10);
  assert.equal(entry.metrics?.outputTokens, 5);
  assert.equal(entry.metrics?.totalTokens, 15);
});

test("a reloaded turn restores provider, duration and decode timing", () => {
  const { entries } = historyToEntries(
    payload([
      assistant({
        text: "好",
        usage: {
          inputTokens: 670,
          outputTokens: 164,
          cacheReadTokens: 8320,
          totalTokens: 9154,
          provider: "opencode-go",
          model: "deepseek-v4.1-flash",
          firstTokenMs: 1650,
          decodeMs: 2360,
          durationMs: 4010,
        },
      }),
    ]),
  );

  const entry = entries[0];
  assert.equal(entry.kind, "assistant");
  if (entry.kind !== "assistant") return;
  assert.equal(entry.durationMs, 4010);
  assert.equal(entry.metrics?.provider, "opencode-go");
  assert.equal(entry.metrics?.model, "deepseek-v4.1-flash");
  assert.equal(entry.metrics?.firstTokenMs, 1650);
  assert.equal(entry.metrics?.decodeMs, 2360);
  assert.equal(entry.metrics?.cacheReadTokens, 8320);
});

test("a message with only a reply stays a single text block", () => {
  const { entries } = historyToEntries(payload([assistant({ text: "只有正文" })]));
  const entry = entries[0];
  assert.equal(entry.kind, "assistant");
  if (entry.kind !== "assistant") return;
  assert.deepEqual(entry.blocks.map((block) => block.kind), ["text"]);
});

test("a reloaded image attachment keeps its path for preview", () => {
  const { entries } = historyToEntries(
    payload([
      {
        role: "user",
        text: "看看这张图",
        timestamp: 2,
        attachments: [
          { name: "images.jpg", path: "C:\\data\\uploads\\abc-images.jpg" },
        ],
      },
    ]),
  );

  const entry = entries[0];
  assert.equal(entry.kind, "user");
  if (entry.kind !== "user") return;
  assert.deepEqual(entry.attachments, [
    { name: "images.jpg", path: "C:\\data\\uploads\\abc-images.jpg" },
  ]);
  assert.equal(entry.attachments?.[0].previewUrl, undefined);
});

test("a user row separates assistant turns", () => {
  const { entries } = historyToEntries(
    payload([
      assistant({ text: "一" }),
      {
        role: "user",
        text: "问",
        timestamp: 2,
      },
      assistant({ text: "二" }),
    ]),
  );

  assert.deepEqual(
    entries.map((entry) => entry.kind),
    ["assistant", "user", "assistant"],
  );
});
