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

test("live titles follow the running tool, else the next step", () => {
  assert.equal(liveGroupTitle([thinking({ running: true })]), "正在分析请求");
  assert.equal(liveGroupTitle([thinking(), tool("bash", true)]), "正在运行命令");
  assert.equal(liveGroupTitle([inject()]), "正在分析请求");
  assert.equal(liveGroupTitle([tool("web_fetch", true)]), "正在访问网页");
  assert.equal(
    liveGroupTitle([thinking(), tool("web_fetch")]),
    "已访问网页，正在思考下一步",
  );
  assert.equal(groupTitle([tool("web_fetch")]), "已访问网页");
});

test("harness web and search kinds map to their own titles", () => {
  assert.equal(processKind(tool("web_fetch")), "webFetch");
  assert.equal(processKind(tool("web_search")), "webSearch");
  assert.equal(processKind(tool("grep")), "search");
  assert.equal(processKind(tool("glob")), "search");
  assert.equal(liveGroupTitle([tool("web_search", true)]), "正在搜索网页");
  assert.equal(liveGroupTitle([tool("grep", true)]), "正在搜索代码");
  assert.equal(groupTitle([tool("web_fetch"), tool("web_search")]), "已访问网页并搜索网页");
});

test("question groups wait for the user", () => {
  assert.equal(liveGroupTitle([tool("ask_user_question", true)]), "等待你的操作");
  assert.equal(groupTitle([tool("ask_user_question")]), "向用户提出了问题");
  assert.equal(processKind(tool("ask_user_question")), "questions");
  // A pending question wins over a concurrently running peer.
  assert.equal(
    liveGroupTitle([tool("ask_user_question", true), tool("bash", true)]),
    "等待你的操作",
  );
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
