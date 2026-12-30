import test from "node:test";
import assert from "node:assert/strict";
import type { TurnBlock } from "../types.ts";
import {
  hasProcessAfter,
  lastTextBlockIndex,
  textsOwnedByProcess,
} from "./processOwnedText.ts";

function process(id: string): TurnBlock {
  return { kind: "process", id, steps: [] };
}

function text(id: string, value = id): TurnBlock {
  return { kind: "text", id, text: value };
}

test("last text with no later process stays the visible answer", () => {
  const blocks = [process("p1"), text("a"), process("p2"), text("final")];
  assert.equal(lastTextBlockIndex(blocks), 3);
  assert.equal(hasProcessAfter(blocks, 1), true);
  assert.equal(hasProcessAfter(blocks, 3), false);
  assert.deepEqual(textsOwnedByProcess(blocks, 0, true), [1]);
  assert.deepEqual(textsOwnedByProcess(blocks, 2, true), []);
});

test("text followed by more process stays inside the process group", () => {
  const blocks = [process("p1"), text("mid"), process("p2")];
  assert.deepEqual(textsOwnedByProcess(blocks, 0, true), [1]);
  assert.deepEqual(textsOwnedByProcess(blocks, 2, true), []);
});

test("all-replies mode owns nothing", () => {
  const blocks = [process("p1"), text("mid"), process("p2"), text("final")];
  assert.deepEqual(textsOwnedByProcess(blocks, 0, false), []);
});
