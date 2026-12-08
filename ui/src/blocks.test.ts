import test from "node:test";
import assert from "node:assert/strict";
import {
  appendText,
  appendThinking,
  assistantSteps,
  assistantText,
  finishThinking,
  newAssistant,
  startThinking,
  startTool,
  startTurn,
  updateTool,
} from "./turns.ts";
import type { AssistantEntry, ToolStep } from "./types";

function tool(id: string, name = "read"): ToolStep {
  return {
    kind: "tool",
    id,
    name,
    args: { path: id },
    content: "",
    isError: false,
    running: true,
    details: null,
  };
}

function kinds(assistant: AssistantEntry): string[] {
  return assistant.blocks.map((block) => block.kind);
}

test("a reply closes the process group and later work opens a new one", () => {
  let assistant = startTurn(newAssistant());
  assistant = startTool(assistant, tool("first"));
  assistant = appendText(assistant, "第一段");
  assistant = startTool(assistant, tool("second"));
  assistant = appendText(assistant, "第二段");

  assert.deepEqual(kinds(assistant), ["process", "text", "process", "text"]);
  assert.equal(assistantText(assistant), "第一段\n\n第二段");
  assert.equal(assistantSteps(assistant).length, 2);
  const [first, second] = assistant.blocks;
  assert.equal(first.kind, "process");
  assert.equal(second.kind, "text");
  if (first.kind === "process") {
    assert.equal(first.steps.length, 1);
    assert.equal((first.steps[0] as ToolStep).id, "first");
  }
  const third = assistant.blocks[2];
  if (third.kind === "process") {
    assert.equal((third.steps[0] as ToolStep).id, "second");
  }
});

test("a new turn never appends reprised text to the previous reply", () => {
  let assistant = startTurn(newAssistant());
  assistant = appendText(assistant, "第一轮");
  assistant = startTurn(assistant);
  assistant = appendText(assistant, "第二轮");

  assert.deepEqual(kinds(assistant), ["text", "text"]);
  assert.equal(assistantText(assistant), "第一轮\n\n第二轮");
  assert.equal(assistant.turnCount, 2);
});

test("thinking, text and tool keep their streamed order", () => {
  let assistant = startTurn(newAssistant());
  assistant = startThinking(assistant);
  assistant = appendThinking(assistant, "想想");
  assistant = finishThinking(assistant);
  assistant = appendText(assistant, "先回答");
  assistant = startTool(assistant, tool("after"));

  assert.deepEqual(kinds(assistant), ["process", "text", "process"]);
  const first = assistant.blocks[0];
  assert.equal(first.kind, "process");
  if (first.kind === "process") {
    assert.equal(first.steps.length, 1);
    assert.equal(first.steps[0].kind, "thinking");
    if (first.steps[0].kind === "thinking") {
      assert.equal(first.steps[0].running, false);
    }
  }
});

test("tool updates reach the group that owns the tool", () => {
  let assistant = startTurn(newAssistant());
  assistant = startTool(assistant, tool("before"));
  assistant = appendText(assistant, "中间");
  assistant = startTool(assistant, tool("after"));
  assistant = updateTool(assistant, "before", (step) => ({
    ...step,
    content: "旧组",
    running: false,
  }));
  assistant = updateTool(assistant, "after", (step) => ({
    ...step,
    content: "新组",
    running: false,
  }));

  const steps = assistantSteps(assistant) as ToolStep[];
  assert.equal(steps[0].content, "旧组");
  assert.equal(steps[1].content, "新组");
});

test("an empty thinking row is dropped without losing its group", () => {
  let assistant = startTurn(newAssistant());
  assistant = startThinking(assistant);
  assistant = startTool(assistant, tool("kept"));
  assistant = finishThinking(assistant);

  assert.equal(assistantSteps(assistant).length, 1);
  assert.deepEqual(kinds(assistant), ["process"]);
});
