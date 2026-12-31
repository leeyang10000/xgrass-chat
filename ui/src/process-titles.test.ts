import test from "node:test";
import assert from "node:assert/strict";
import {
  formatCountBuckets,
  groupActivity,
  groupTitle,
  liveGroupTitle,
  liveHeadTitle,
  processCounts,
  processKind,
  runningPreview,
  thinkingPreview,
} from "./process-titles.ts";
import { translate } from "./locale/translate.ts";
import type { Step } from "./types.ts";

const t = (key: string, vars?: Record<string, string | number>) =>
  translate("zh", key, vars);
const en = (key: string, vars?: Record<string, string | number>) =>
  translate("en", key, vars);

function thinking(partial: Partial<Extract<Step, { kind: "thinking" }>> = {}): Step {
  return { kind: "thinking", id: "t", text: "hi", running: false, ...partial };
}

function tool(name: string, running = false, content = ""): Step {
  return {
    kind: "tool",
    id: name,
    name,
    args: {},
    content,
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
  assert.equal(groupTitle([thinking()], t), "已完成分析");
});

test("command groups compose without a step count", () => {
  assert.equal(groupTitle([tool("bash")], t), "执行了命令");
  assert.equal(groupTitle([thinking(), tool("bash")], t), "执行了命令并完成分析");
});

test("three kinds join with a Chinese comma", () => {
  assert.equal(
    groupTitle([thinking(), tool("read"), tool("bash")], t),
    "执行了命令，读取文件，完成分析",
  );
});

test("live titles follow the running tool, else the next step", () => {
  assert.equal(liveGroupTitle([thinking({ running: true })], t), "正在思考");
  assert.equal(liveGroupTitle([thinking(), tool("bash", true)], t), "正在运行");
  assert.equal(liveGroupTitle([inject()], t), "正在思考");
  assert.equal(liveGroupTitle([tool("web_fetch", true)], t), "正在访问");
  assert.equal(
    liveGroupTitle([thinking(), tool("web_fetch")], t),
    "已访问网页，正在思考下一步",
  );
  assert.equal(groupTitle([tool("web_fetch")], t), "已访问网页");
});

test("live head names the running tool or the next step, never the finished work", () => {
  assert.equal(liveHeadTitle([thinking(), tool("bash", true)], t), "正在运行");
  // A finished tool does not repeat its completed title in the group head.
  assert.equal(liveHeadTitle([thinking(), tool("bash")], t), "正在思考");
  assert.equal(liveHeadTitle([thinking()], t), "正在思考");
  assert.equal(liveHeadTitle([inject()], t), "正在思考");
  assert.equal(liveHeadTitle([tool("ask_user_question", true)], t), "等待操作");
  assert.equal(
    liveHeadTitle([thinking(), tool("web_fetch")], en),
    "Thinking about the next step",
  );
});

test("compact group preview follows the same live line as the thinking row", () => {
  const step = thinking({ running: true, text: "first\n**latest**\n" });
  assert.equal(step.kind, "thinking");
  const steps = [tool("bash"), step, inject()];
  assert.equal(runningPreview(steps, t, false), "latest");
  assert.equal(runningPreview(steps, t, false), thinkingPreview(step));
  assert.equal(runningPreview([thinking()], t, false), "");
  assert.equal(runningPreview([thinking({ running: true, text: "  " })], t, false), "");
});

test("compact group preview keeps tool output hidden without showing stale thinking", () => {
  const steps = [thinking({ running: true }), tool("bash", true, "first\noutput")];
  assert.equal(runningPreview(steps, t, false), "");
  assert.equal(runningPreview(steps, t, true), "output");
});

test("harness web and search kinds map to their own titles", () => {
  assert.equal(processKind(tool("web_fetch")), "webFetch");
  assert.equal(processKind(tool("web_search")), "webSearch");
  assert.equal(processKind(tool("grep")), "search");
  assert.equal(processKind(tool("glob")), "search");
  assert.equal(liveGroupTitle([tool("web_search", true)], t), "正在搜索");
  assert.equal(liveGroupTitle([tool("grep", true)], t), "正在搜索");
  assert.equal(
    groupTitle([tool("web_fetch"), tool("web_search")], t),
    "已访问网页并搜索网页",
  );
});

test("orchestration tools group as subagent work", () => {
  assert.equal(processKind(tool("dispatch_task")), "subagents");
  assert.equal(processKind(tool("send_subagent")), "subagents");
  assert.equal(processKind(tool("sub_agent")), "subagents");
  assert.equal(processKind(tool("agent_class")), "subagents");
});

test("question groups wait for the user", () => {
  assert.equal(liveGroupTitle([tool("ask_user_question", true)], t), "等待操作");
  assert.equal(groupTitle([tool("ask_user_question")], t), "向用户提出了问题");
  assert.equal(processKind(tool("ask_user_question")), "questions");
  // A pending question wins over a concurrently running peer.
  assert.equal(
    liveGroupTitle([tool("ask_user_question", true), tool("bash", true)], t),
    "等待操作",
  );
});

test("processKind maps inject and shell tools", () => {
  assert.equal(processKind(inject()), "context");
  assert.equal(processKind(tool("pwsh")), "commands");
  assert.equal(processKind(tool("mcp_call")), "tools");
  assert.equal(processKind(tool("mcp__fake__echo")), "tools");
  assert.equal(processKind(tool("skill")), "tools");
});

test("present reads as a delivery in process titles", () => {
  assert.equal(processKind(tool("present")), "present");
  assert.equal(groupTitle([tool("present")], t), "已交付文件");
  assert.equal(liveGroupTitle([tool("present", true)], t), "正在交付");
  assert.equal(groupTitle([tool("present")], en), "Delivered files");
});

test("a single generic tool is titled by its human name", () => {
  const dateResult = JSON.stringify({
    local: "2026-12-12T23:16:00+08:00",
    utc: "2026-12-12T15:16:00Z",
    offset: "+0800",
    weekday: "Saturday",
    unix: 1765542960,
  });
  assert.equal(groupTitle([tool("date", false, dateResult)], t), "获取时间");
  // Two different generic tools keep the bucket title.
  assert.equal(
    groupTitle([tool("date", false, dateResult), tool("memory")], t),
    "已调用工具",
  );
});

test("settled activity is the ranked first kind", () => {
  assert.equal(groupActivity([thinking(), tool("bash")], false), "commands");
  assert.equal(groupActivity([thinking()], true), "thinking");
});

test("process counts bucket steps and omit empty buckets", () => {
  const steps = [
    tool("bash"),
    tool("pwsh"),
    tool("edit"),
    tool("write"),
    thinking(),
    thinking(),
    tool("read"),
    tool("mcp_call"),
  ];
  assert.equal(
    processCounts(steps, t),
    "+ 2 条命令，2 次修改，2 次思考，1 次读取，1 个工具",
  );
  assert.equal(processCounts([], t), "");
  // Context injections are notes, not counted tool work.
  assert.equal(processCounts([inject()], t), "");
});

test("English dictionaries compose titles and counts", () => {
  assert.equal(groupTitle([thinking()], en), "Analyzed request");
  assert.equal(groupTitle([tool("web_fetch")], en), "Fetched web page");
  assert.equal(liveGroupTitle([thinking({ running: true })], en), "Analyzing request");
  assert.equal(
    groupTitle([tool("bash"), tool("edit")], en),
    "Ran command and edited file",
  );
  assert.equal(
    processCounts([tool("bash"), thinking(), thinking()], en),
    "+ 1 command, 2 thoughts",
  );
});

test("formatCountBuckets uses the same overlay vocabulary", () => {
  assert.equal(
    formatCountBuckets(
      { commands: 1084, edits: 46, thoughts: 2, reads: 246, tools: 1 },
      t,
    ),
    "+ 1084 条命令，46 次修改，2 次思考，246 次读取，1 个工具",
  );
  assert.equal(formatCountBuckets(undefined, t), "");
  assert.equal(formatCountBuckets({}, t), "");
});
