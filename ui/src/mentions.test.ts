import test from "node:test";
import assert from "node:assert/strict";
import {
  deleteMentionAt,
  extractDraft,
  insertMention,
  mentionQuery,
  mentionToken,
  pruneMentions,
  stripMention,
} from "./mentions.ts";
import type { WorkspaceEntry, WorkspaceMention } from "./types.ts";

const file: WorkspaceEntry = { path: "src/main.ts", kind: "file" };
const dir: WorkspaceEntry = { path: "crates/xgrass-core", kind: "dir" };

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

test("insertMention adds a trailing space and a dir slash", () => {
  const range = mentionQuery("see @cr", 7);
  assert.ok(range);
  const inserted = insertMention("see @cr", range, dir);
  assert.equal(inserted.text, "see @crates/xgrass-core/ ");
  assert.equal(inserted.caret, inserted.text.length);

  const fileRange = mentionQuery("@src", 4);
  assert.ok(fileRange);
  assert.equal(insertMention("@src", fileRange, file).text, "@src/main.ts ");
});

test("tokens encode the file or directory kind", () => {
  assert.equal(mentionToken(file), "@src/main.ts");
  assert.equal(mentionToken(dir), "@crates/xgrass-core/");
});

test("extractDraft keeps the visible tokens and the structured references", () => {
  const mentions: WorkspaceMention[] = [
    { path: "src/main.ts", kind: "file" },
    { path: "crates/xgrass-core", kind: "dir" },
  ];
  const draft = "检查 @src/main.ts 和 @crates/xgrass-core/ 的实现";
  const extracted = extractDraft(draft, mentions);
  assert.equal(extracted.text, draft);
  assert.deepEqual(extracted.mentions, mentions);
});

test("stale references are dropped after the token is edited away", () => {
  const mentions: WorkspaceMention[] = [
    { path: "src/main.ts", kind: "file" },
  ];
  assert.deepEqual(pruneMentions("no reference here", mentions), []);
  assert.equal(pruneMentions("@src/main.ts please look", mentions).length, 1);
  assert.equal(stripMention("@src/main.ts please look", mentions[0]), "please look");
});

test("Backspace removes a whole mention token", () => {
  const text = "look @src/main.ts";
  const deleted = deleteMentionAt(text, text.length);
  assert.deepEqual(deleted, {
    text: "look",
    caret: 4,
    token: "@src/main.ts",
  });
  assert.equal(deleteMentionAt("plain text", 10), null);
  assert.equal(deleteMentionAt("look @", 6), null);
});
