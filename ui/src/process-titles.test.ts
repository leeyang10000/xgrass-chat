import test from "node:test";
import assert from "node:assert/strict";
import {
  groupActivity,
  groupTitle,
  liveGroupTitle,
  processKind,
} from "./process-titles.ts";
import type { Step } from "./types.ts";

function thinking(partial: Partial<Extract<Step, { kind: "thinking" }>> = {}): Step {
  return { kind: "thinking", id: "t", text: "hi", running: false, ...partial };
}

function tool(name: string, running = false): Step {
  return {
    kind: "tool",
    id: name,
    name,
    args: {},
    content: "",
    isError: false,
    running,
  };
}

function inject(): Step {
  return {
    kind: "inject",
    id: "i",
    producer: "time-context",
    label: "time-context",
    form: "snapshot",
    text: "now",
  };
}

test("thinking-only groups settle as 已完成分析", () => {
  assert.equal(groupTitle([thinking()]), "已完成分析");
});

test("command groups compose without a step count", () => {
  assert.equal(groupTitle([tool("bash")]), "执行了命令");
  assert.equal(groupTitle([thinking(), tool("bash")]), "执行了命令并完成分析");
});

test("three kinds join with a Chinese comma", () => {
  assert.equal(
    groupTitle([thinking(), tool("read"), tool("bash")]),
    "执行了命令，读取文件，完成分析",
  );
});

test("live titles follow the running tool, else 正在分析请求", () => {
  assert.equal(liveGroupTitle([thinking({ running: true })]), "正在分析请求");
  assert.equal(liveGroupTitle([thinking(), tool("bash", true)]), "正在运行命令");
  assert.equal(liveGroupTitle([inject()]), "正在分析请求");
});

test("processKind maps inject and shell tools", () => {
  assert.equal(processKind(inject()), "context");
  assert.equal(processKind(tool("pwsh")), "commands");
  assert.equal(processKind(tool("mcp_call")), "tools");
});

test("settled activity is the ranked first kind", () => {
  assert.equal(groupActivity([thinking(), tool("bash")], false), "commands");
  assert.equal(groupActivity([thinking()], true), "thinking");
});
