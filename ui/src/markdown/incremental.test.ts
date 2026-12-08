import test from "node:test";
import assert from "node:assert/strict";
import { fromMarkdown } from "mdast-util-from-markdown";
import { IncrementalMarkdownParser } from "./incremental.ts";

function parse(text: string) {
  return fromMarkdown(text);
}

test("keeps the last two blocks in the tail until a third can freeze", () => {
  const parser = new IncrementalMarkdownParser(parse);
  const one = parser.update("alpha\n\n");
  assert.equal(one.frozen.length, 0);
  assert.equal(one.tail.length, 1);

  const two = parser.update("alpha\n\nbeta\n\n");
  assert.equal(two.frozen.length, 0);
  assert.equal(two.tail.length, 2);

  const three = parser.update("alpha\n\nbeta\n\ngamma\n\n");
  assert.equal(three.frozen.length, 1);
  assert.equal(three.tail.length, 2);
  assert.equal(three.frozen[0]?.node.type, "paragraph");
});

test("identical text returns the previous freeze split", () => {
  const parser = new IncrementalMarkdownParser(parse);
  const first = parser.update("hello\n\nworld\n");
  const second = parser.update("hello\n\nworld\n");
  assert.equal(first, second);
});

test("non-append input bumps generation and drops the frozen prefix", () => {
  const parser = new IncrementalMarkdownParser(parse);
  const first = parser.update("alpha\n\nbeta\n\ngamma\n\n");
  assert.ok(first.frozen.length > 0);
  const reset = parser.update("other\n\n");
  assert.ok(reset.generation > first.generation);
  assert.equal(reset.frozen.length, 0);
});

test("appending to a frozen document only reparses the tail", () => {
  const parser = new IncrementalMarkdownParser(parse);
  const before = parser.update("alpha\n\nbeta\n\ngamma");
  const after = parser.update("alpha\n\nbeta\n\ngamma more");
  assert.equal(after.generation, before.generation);
  assert.equal(after.frozen.length, before.frozen.length);
  assert.equal(after.frozen[0]?.key, before.frozen[0]?.key);
  assert.ok(after.tail.length >= 1);
});
