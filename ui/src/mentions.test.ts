import test from "node:test";
import assert from "node:assert/strict";
import {
  extractDraft,
  mentionQuery,
  stripMentionQuery,
} from "./mentions.ts";
import type { WorkspaceMention } from "./types.ts";

test("mentionQuery only opens after whitespace and stops at a space", () => {
  assert.deepEqual(mentionQuery("@src", 4), { start: 0, end: 4, query: "src" });
  assert.deepEqual(mentionQuery("look @src/ma", 12), {
    start: 5,
    end: 12,
    query: "src/ma",
  });
  // The whole token is replaced even when the caret sits in its middle.
  assert.deepEqual(mentionQuery("look @src/ma", 9), {
    start: 5,
    end: 12,
    query: "src",
  });
  assert.equal(mentionQuery("mail a@b.com", 12), null);
  assert.equal(mentionQuery("look @src done", 14), null);
  assert.equal(mentionQuery("", 0), null);
});

test("stripMentionQuery clears the fragment without disturbing the sentence", () => {
  const middle = mentionQuery("see @cr now", 7);
  assert.ok(middle);
  assert.deepEqual(stripMentionQuery("see @cr now", middle), {
    text: "see now",
    caret: 3,
  });

  const start = mentionQuery("@src", 4);
  assert.ok(start);
  assert.deepEqual(stripMentionQuery("@src", start), { text: "", caret: 0 });

  const end = mentionQuery("look @src", 9);
  assert.ok(end);
  assert.deepEqual(stripMentionQuery("look @src", end), {
    text: "look",
    caret: 4,
  });
});

test("extractDraft sends every chip and the prompt text as-is", () => {
  const mentions: WorkspaceMention[] = [
    { path: "src/main.ts", kind: "file" },
    { path: "crates/xgrass-core", kind: "dir" },
  ];
  const extracted = extractDraft("  检查这两个文件的实现  ", mentions);
  assert.equal(extracted.text, "检查这两个文件的实现");
  assert.deepEqual(extracted.mentions, mentions);
});
