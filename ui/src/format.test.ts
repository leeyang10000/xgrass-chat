import test from "node:test";
import assert from "node:assert/strict";
import {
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
