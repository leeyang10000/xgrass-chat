import test from "node:test";
import assert from "node:assert/strict";
import {
  formatDuration,
  formatExactDateTime,
  formatRelativeTime,
  parseJsonResult,
  resultPreview,
  toolPresentation,
} from "./format.ts";
import { translate } from "./locale/translate.ts";

const t = (key: string, vars?: Record<string, string | number>) =>
  translate("zh", key, vars);
const en = (key: string, vars?: Record<string, string | number>) =>
  translate("en", key, vars);

const DATE_RESULT = JSON.stringify(
  {
    local: "2026-12-12T23:16:00+08:00",
    utc: "2026-12-12T15:16:00Z",
    offset: "+0800",
    weekday: "Saturday",
    unix: 1765542960,
  },
  null,
  2,
);

test("date uses its human title and a local-time summary", () => {
  const presentation = toolPresentation("date", {}, false, DATE_RESULT, t);
  assert.equal(presentation.title, "获取时间");
  assert.equal(presentation.summary, "2026-12-12 23:16 · Saturday");
  assert.equal(
    toolPresentation("date", {}, true, "", t).title,
    "正在获取时间",
  );
  assert.equal(
    toolPresentation("date", {}, false, DATE_RESULT, en).title,
    "Got the time",
  );
});

test("unknown tools show their id and never preview a bare brace", () => {
  const presentation = toolPresentation(
    "custom_tool",
    {},
    false,
    '{\n  "ok": true\n}',
    t,
  );
  assert.match(presentation.title, /custom_tool/);
  assert.notEqual(presentation.title, "工具调用");
  assert.equal(presentation.summary, "true");
  assert.equal(
    toolPresentation("custom_tool", {}, true, "", t).title,
    "正在调用 custom_tool",
  );

  const partial = toolPresentation("custom_tool", undefined, false, "{\n", t);
  assert.equal(partial.summary, "custom_tool");
  assert.equal(resultPreview("{\n"), "");
});

test("JSON previews prefer readable fields before the first values", () => {
  assert.equal(resultPreview(DATE_RESULT), "2026-12-12T23:16:00+08:00");
  assert.equal(
    resultPreview('{"id":"m1","text":"likes tea","title":"note"}'),
    "likes tea",
  );
  assert.equal(resultPreview('{"a":1,"b":2,"c":3,"d":4}'), "1 · 2 · 3");
  assert.equal(parseJsonResult("plain text"), undefined);
});

test("write and edit rows put filename and counts in the title", () => {
  const write = toolPresentation(
    "write",
    { file_path: "src/foo.txt", content: "a\nb" },
    false,
    "Wrote 3 bytes",
    t,
  );
  assert.equal(write.title, "写入 foo.txt (+2)");
  assert.equal(write.summary, "a");
  assert.equal(
    toolPresentation(
      "write",
      { file_path: "src/foo.txt", content: "a" },
      true,
      "",
      t,
    ).title,
    "正在写入 foo.txt",
  );
  const edit = toolPresentation(
    "edit",
    { file_path: "src/foo.txt", old_string: "a\nb", new_string: "c" },
    false,
    "",
    t,
  );
  assert.equal(edit.title, "修改 foo.txt (+1 −2)");
  assert.equal(edit.summary, "c");
});

test("apply_patch presents intended edits instead of Applied patch", () => {
  const single = toolPresentation(
    "apply_patch",
    { input: "*** Begin Patch\n*** Add File: a.txt\n+hello\n*** End Patch" },
    false,
    "Applied patch",
    t,
  );
  assert.equal(single.title, "修改 a.txt (+1 −0)");
  assert.notEqual(single.summary, "Applied patch");
  const multi = toolPresentation(
    "apply_patch",
    {
      input:
        "*** Begin Patch\n*** Add File: a.txt\n+hello\n*** Update File: b.txt\n@@\n-x\n+y\n*** End Patch",
    },
    false,
    "Applied patch",
    t,
  );
  assert.equal(multi.title, "修改了 2 个文件");
  assert.equal(multi.summary, "+2 −1");
});

test("memory and coordinator tools leave the default branch", () => {
  const memory = toolPresentation(
    "memory",
    { action: "add" },
    false,
    '{"id":"m1","text":"likes tea"}',
    t,
  );
  assert.equal(memory.title, "记忆");
  assert.equal(memory.summary, "add · likes tea");

  assert.equal(
    toolPresentation("dispatch_task", {}, true, "", t).title,
    "正在分派任务",
  );
  assert.equal(
    toolPresentation("agent_class", {}, false, "", t).title,
    "管理子智能体类型",
  );
  assert.equal(
    toolPresentation("send_subagent", {}, false, "", t).title,
    "向子智能体发送消息",
  );
});

test("an interrupt action presents as interrupting the task", () => {
  const byArg = toolPresentation(
    "send_subagent",
    { sub_agent_id: 3, action: "interrupt" },
    false,
    "",
    t,
  );
  assert.equal(byArg.title, "中断任务");
  assert.equal(
    toolPresentation(
      "send_subagent",
      { sub_agent_id: 3, action: "interrupt" },
      true,
      "",
      t,
    ).title,
    "正在中断任务",
  );

  const byResult = toolPresentation(
    "send_subagent",
    { sub_agent_id: 3 },
    false,
    '{"subAgentId":3,"interrupted":true,"mode":"stop","live":false}',
    t,
  );
  assert.equal(byResult.title, "中断任务");
  assert.equal(
    toolPresentation(
      "send_subagent",
      { sub_agent_id: 3 },
      false,
      '{"interrupted":true,"mode":"stop"}',
      en,
    ).title,
    "Interrupted task",
  );
  // A normal message delivery keeps the sending title.
  assert.equal(
    toolPresentation(
      "send_subagent",
      { sub_agent_id: 3, message: "继续" },
      false,
      '{"delivered":true,"mode":"now"}',
      t,
    ).title,
    "向子智能体发送消息",
  );
});

test("a delivered send shows the sent message, not the JSON result", () => {
  const presentation = toolPresentation(
    "send_subagent",
    { sub_agent_id: 3, message: "要的是二次元可爱风的" },
    false,
    '{"delivered":true,"mode":"now"}',
    t,
  );
  assert.equal(presentation.summary, "要的是二次元可爱风的");
  // Without a message the result stays visible.
  assert.equal(
    toolPresentation(
      "send_subagent",
      { sub_agent_id: 3 },
      false,
      '{"delivered":true}',
      t,
    ).summary,
    "true",
  );
});

test("relative timestamps use 刚刚 / 今天 / 昨天 and toggle to exact seconds", () => {
  const now = new Date(2026, 11, 27, 14, 53, 5);
  assert.equal(formatRelativeTime(now.getTime() - 12_000, now, "zh"), "刚刚");
  assert.equal(
    formatRelativeTime(new Date(2026, 11, 27, 9, 8, 0).getTime(), now, "zh"),
    "今天 09:08",
  );
  assert.equal(
    formatRelativeTime(new Date(2026, 11, 26, 21, 4, 0).getTime(), now, "zh"),
    "昨天 21:04",
  );
  assert.equal(
    formatRelativeTime(new Date(2026, 11, 24, 8, 0, 0).getTime(), now, "zh"),
    "星期四 08:00",
  );
  assert.equal(
    formatRelativeTime(new Date(2026, 6, 1, 12, 0, 0).getTime(), now, "zh"),
    "7月1日 12:00",
  );
  assert.equal(
    formatRelativeTime(new Date(2025, 11, 27, 14, 53, 0).getTime(), now, "zh"),
    "2025年12月27日 14:53",
  );
  assert.equal(
    formatExactDateTime(new Date(2026, 11, 27, 14, 6, 5).getTime(), "zh"),
    "2026年12月27日 14:06:05",
  );
  assert.equal(formatRelativeTime(now.getTime() - 3_000, now, "en"), "Just now");
  assert.equal(
    formatRelativeTime(new Date(2026, 11, 27, 9, 8, 0).getTime(), now, "en"),
    "Today 09:08",
  );
});

test("fold elapsed time uses compact d h m s units", () => {
  assert.equal(formatDuration(1000), "1s");
  assert.equal(formatDuration(3230), "3s");
  assert.equal(formatDuration(65_000), "1m 5s");
  assert.equal(formatDuration(7_200_000), "2h");
});
