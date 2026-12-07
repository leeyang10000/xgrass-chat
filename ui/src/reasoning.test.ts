import test from "node:test";
import assert from "node:assert/strict";
import { firstLine, latestCompletedParagraphFirstLine } from "./reasoning.ts";

test("settled preview keeps only the first line", () => {
  assert.equal(firstLine("The user asks\nabout math"), "The user asks");
  assert.equal(firstLine("single line"), "single line");
  assert.equal(firstLine(""), "");
});

test("streaming preview waits for the first line to finish", () => {
  assert.equal(latestCompletedParagraphFirstLine("The user asks about streaming"), "");
  assert.equal(latestCompletedParagraphFirstLine("The user asks about\nstreaming"), "The user asks about");
});

test("streaming preview advances only on completed paragraphs", () => {
  const text = [
    "First paragraph line",
    "continued here",
    "",
    "Second paragraph line",
    "more of the second",
    "",
    "Third paragraph still growing",
  ].join("\n");
  assert.equal(latestCompletedParagraphFirstLine(text), "Second paragraph line");
});

test("a blank first paragraph does not replace the preview", () => {
  assert.equal(latestCompletedParagraphFirstLine("\n\nFirst real line\n\nnext"), "First real line");
});

test("carriage returns behave like newlines", () => {
  assert.equal(
    latestCompletedParagraphFirstLine("First line\r\nmore\r\n\r\nSecond line\r\nmore"),
    "Second line",
  );
});
