import test from "node:test";
import assert from "node:assert/strict";
import {
  DEFAULT_TASK_SIDEBAR_WIDTH,
  MAX_TASK_SIDEBAR_WIDTH,
  MIN_TASK_SIDEBAR_WIDTH,
  clampTaskSidebarWidth,
  filterTaskCards,
  latestTaskCards,
  normalizeTaskSidebarWidth,
  taskSidebarWidthForKey,
  taskSidebarWidthFromPointer,
} from "./taskList.ts";
import type { AssistantEntry, Entry, UserEntry } from "../types.ts";

function user(id: string): UserEntry {
  return {
    kind: "user",
    id,
    text: "go",
    timestamp: 1,
    attachments: [],
  };
}

function assistant(
  id: string,
  taskCards: AssistantEntry["taskCards"],
): AssistantEntry {
  return {
    kind: "assistant",
    id,
    blocks: [],
    cards: [],
    planCards: [],
    taskCards,
    taskReports: [],
    presented: [],
    citations: [],
    live: false,
    startedAt: 1,
    finalized: true,
  };
}

test("latest task cards keep the newest status per id and skip user rows", () => {
  const entries: Entry[] = [
    user("u1"),
    assistant("a1", [
      {
        taskId: 3,
        subAgentId: 1,
        subAgentName: "worker",
        classId: 1,
        className: "general",
        task: "first",
        status: "running",
        createdAt: "2026-12-29T01:00:00.000Z",
      },
    ]),
    assistant("a2", [
      {
        taskId: 3,
        subAgentId: 1,
        subAgentName: "worker",
        classId: 1,
        className: "general",
        task: "first",
        status: "completed",
      },
      {
        taskId: 8,
        subAgentId: 2,
        subAgentName: "other",
        classId: 1,
        className: "general",
        task: "later",
        status: "working",
      },
    ]),
  ];
  const cards = latestTaskCards(entries);
  assert.deepEqual(
    cards.map((card) => [card.taskId, card.status, card.createdAt]),
    [
      [8, "working", 1],
      [3, "completed", "2026-12-29T01:00:00.000Z"],
    ],
  );
});

test("task list search matches id, title, worker and status label", () => {
  const tasks = latestTaskCards([
    assistant("a1", [
      {
        taskId: 11,
        subAgentId: 1,
        subAgentName: "weather",
        classId: 1,
        className: "general",
        task: "查北京明天天气",
        title: "北京天气",
        status: "completed",
      },
      {
        taskId: 5,
        subAgentId: 2,
        subAgentName: "snake",
        classId: 1,
        className: "general",
        task: "查西安天气背景成因",
        status: "interrupted",
      },
    ]),
  ]);
  assert.deepEqual(
    filterTaskCards(tasks, "天气", () => "").map((task) => task.taskId),
    [11, 5],
  );
  assert.deepEqual(
    filterTaskCards(tasks, "#5", () => "").map((task) => task.taskId),
    [5],
  );
  assert.deepEqual(
    filterTaskCards(tasks, "snake", () => "").map((task) => task.taskId),
    [5],
  );
  assert.deepEqual(
    filterTaskCards(tasks, "已中断", (status) =>
      status === "interrupted" ? "已中断" : "已完成",
    ).map((task) => task.taskId),
    [5],
  );
  assert.equal(filterTaskCards(tasks, "  ", () => "").length, 2);
});

test("task sidebar width clamps, follows the pointer, and has keyboard steps", () => {
  assert.equal(clampTaskSidebarWidth(240), 240);
  assert.equal(clampTaskSidebarWidth(100), MIN_TASK_SIDEBAR_WIDTH);
  assert.equal(clampTaskSidebarWidth(900), MAX_TASK_SIDEBAR_WIDTH);
  assert.equal(clampTaskSidebarWidth(Number.NaN), DEFAULT_TASK_SIDEBAR_WIDTH);
  assert.equal(clampTaskSidebarWidth(400, 300), 300);
  assert.equal(normalizeTaskSidebarWidth("320"), 320);
  assert.equal(normalizeTaskSidebarWidth("nope"), DEFAULT_TASK_SIDEBAR_WIDTH);
  assert.equal(taskSidebarWidthFromPointer(340, 100), 240);
  assert.equal(taskSidebarWidthFromPointer(40, 100), MIN_TASK_SIDEBAR_WIDTH);
  assert.equal(taskSidebarWidthFromPointer(700, 100), MAX_TASK_SIDEBAR_WIDTH);
  assert.equal(taskSidebarWidthFromPointer(500, 100, 300), 300);
  assert.equal(taskSidebarWidthForKey(240, "ArrowRight"), 256);
  assert.equal(taskSidebarWidthForKey(240, "ArrowLeft"), 224);
  assert.equal(taskSidebarWidthForKey(200, "Home"), MIN_TASK_SIDEBAR_WIDTH);
  assert.equal(taskSidebarWidthForKey(200, "End"), MAX_TASK_SIDEBAR_WIDTH);
  assert.equal(taskSidebarWidthForKey(240, "Tab"), null);
});
