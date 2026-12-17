import test from "node:test";
import assert from "node:assert/strict";
import {
  formatBodyWithQuotes,
  formatQuoteText,
  messageQuoteRanges,
  parseQuotedMessage,
  quoteTextOf,
} from "./quotes.ts";

test("quote formatting prefixes every line and normalizes line endings", () => {
  assert.equal(formatQuoteText("first\r\nsecond\nthird"), "> first\n> second\n> third");
  assert.equal(formatQuoteText(""), "> ");
});

test("quote decoding removes one blockquote level per line", () => {
  assert.equal(quoteTextOf("> first\r\n  > > nested\n>third"), "first\n> nested\nthird");
});

test("quote ranges preserve offsets and ignore comparisons or empty quotes", () => {
  const text = "before\n\n> first\n> line\n\n> second\n\nafter";
  assert.deepEqual(messageQuoteRanges(text), [
    { start: 8, end: 22 },
    { start: 24, end: 32 },
  ]);
  assert.deepEqual(messageQuoteRanges("a > b\n    > code\n> \n>"), []);
});

test("sending prepends quote blocks and keeps the draft body", () => {
  assert.equal(formatBodyWithQuotes(["quoted line"], "task"), "> quoted line\n\ntask");
  assert.equal(
    formatBodyWithQuotes(["a\nb", "c"], "task"),
    "> a\n> b\n\n> c\n\ntask",
  );
  assert.equal(formatBodyWithQuotes(["only quote"], ""), "> only quote");
  assert.equal(formatBodyWithQuotes([], "task"), "task");
});

test("sent messages decode leading quote runs and leave the body intact", () => {
  assert.deepEqual(parseQuotedMessage("> a\n> b\n\nhello\nworld"), {
    quotes: ["a\nb"],
    body: "hello\nworld",
  });
  assert.deepEqual(parseQuotedMessage("> a\n\n> b\n\nhello"), {
    quotes: ["a", "b"],
    body: "hello",
  });
  assert.deepEqual(parseQuotedMessage("> only"), { quotes: ["only"], body: "" });
  assert.deepEqual(parseQuotedMessage("hello\n> not leading"), {
    quotes: [],
    body: "hello\n> not leading",
  });
  assert.deepEqual(parseQuotedMessage("plain"), { quotes: [], body: "plain" });
});
