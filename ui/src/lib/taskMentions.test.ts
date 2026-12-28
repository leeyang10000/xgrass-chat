import test from "node:test";
import assert from "node:assert/strict";
import {
  mentionedTaskIds,
  mergeTaskMentionRefs,
  splitTaskMentions,
  taskMentionsFromEntry,
} from "./taskMentions.ts";

const researcher = {
  taskId: 13,
  subAgentName: "researcher",
  task: "look up prices",
  status: "running",
  subAgentId: 2,
};

const writer = {
  taskId: 8,
  subAgentName: "writer",
  task: "draft",
  status: "completed",
  subAgentId: 3,
};

test("task mention split highlights 任务 #id and Task #id with the agent name source", () => {
  const parts = splitTaskMentions("已派发 任务 #13 去查价", [researcher]);
  assert.equal(parts.length, 3);
  assert.deepEqual(parts[0], { kind: "text", value: "已派发 " });
  assert.equal(parts[1]?.kind, "task");
  if (parts[1]?.kind === "task") assert.equal(parts[1].task.subAgentName, "researcher");
  assert.deepEqual(parts[2], { kind: "text", value: " 去查价" });
  const english = splitTaskMentions("See Task #13 next.", [researcher]);
  assert.equal(english[1]?.kind, "task");
});

test("a trailing · agent name is consumed so the chip is not duplicated", () => {
  const parts = splitTaskMentions("已创建 任务 #13 · researcher，正在处理。", [
    researcher,
  ]);
  assert.equal(parts.length, 3);
  assert.deepEqual(parts[0], { kind: "text", value: "已创建 " });
  assert.equal(parts[1]?.kind, "task");
  assert.deepEqual(parts[2], { kind: "text", value: "，正在处理。" });
});

test("bare #id only matches a known task and ignores unknown hashes", () => {
  const parts = splitTaskMentions("follow #13 not #99 or ##13", [researcher]);
  const tasks = parts.filter((part) => part.kind === "task");
  assert.equal(tasks.length, 1);
  assert.equal(tasks[0]?.kind, "task");
  if (tasks[0]?.kind === "task") assert.equal(tasks[0].task.taskId, 13);
});

test("mentioned ids cover both cards and reports", () => {
  const tasks = taskMentionsFromEntry({
    taskCards: [
      {
        taskId: 13,
        subAgentId: 2,
        subAgentName: "researcher",
        classId: 1,
        className: "general",
        task: "look up",
        status: "running",
      },
    ],
    taskReports: [
      {
        taskId: 8,
        subAgentId: 3,
        subAgentName: "writer",
        task: "draft",
        summary: "done",
        status: "completed",
      },
    ],
  });
  assert.deepEqual(
    tasks.map((task) => task.taskId).sort((a, b) => a - b),
    [8, 13],
  );
  assert.deepEqual([...mentionedTaskIds("Task #8 and 任务 #13", tasks)].sort((a, b) => a - b), [
    8, 13,
  ]);
  assert.ok(!mentionedTaskIds("nothing here", tasks).has(writer.taskId));
});

test("session-wide mentions highlight a task that is not on this entry", () => {
  const parts = splitTaskMentions(
    "任务 #12 已按你的要求停止，没有结果产出。",
    mergeTaskMentionRefs(
      [],
      [
        {
          taskId: 12,
          subAgentName: "weather",
          task: "查深圳实时天气",
          status: "interrupted",
          subAgentId: 2,
        },
      ],
    ),
  );
  assert.equal(parts[0]?.kind, "task");
  if (parts[0]?.kind === "task") assert.equal(parts[0].task.taskId, 12);
  assert.equal(parts[1]?.kind, "text");
});
