import test from "node:test";
import assert from "node:assert/strict";
import { firstLine, lastLine } from "./reasoning.ts";

test("settled preview keeps only the first line", () => {
  assert.equal(firstLine("The user asks\nabout math"), "The user asks");
  assert.equal(firstLine("single line"), "single line");
  assert.equal(firstLine(""), "");
});

test("live preview follows the last non-empty line", () => {
  assert.equal(lastLine("first line\nstill writing the second"), "still writing the second");
  assert.equal(lastLine("first\n\n  second  \n"), "second");
  assert.equal(lastLine("only line"), "only line");
  assert.equal(lastLine(""), "");
  assert.equal(lastLine("first\r\nsecond\r\n"), "second");
  // A terminal progress line rewrites itself with carriage returns.
  assert.equal(lastLine("loading 10%\rloading 60%"), "loading 60%");
});
