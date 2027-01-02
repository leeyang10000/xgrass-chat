import test from "node:test";
import assert from "node:assert/strict";
import { createDraftTaskTracker } from "./draftTasks.ts";
import { translate } from "../locale/translate.ts";
import type { TaskCard, TaskListPayload } from "../types.ts";

function card(overrides: Partial<TaskCard> = {}): TaskCard {
  return {
    taskId: 17,
    sessionId: null,
    subAgentId: 3,
    subAgentName: "task",
    classId: 1,
    className: "worker",
    task: "",
    title: "新任务",
    status: "draft",
    ...overrides,
  };
}

const started = card({ status: "running", task: "写周报", title: "写周报", sessionId: "s1" });

function page(tasks: TaskCard[], hasMore = false): TaskListPayload {
  return { tasks, hasMore, beforeId: null, total: tasks.length };
}

const tick = (ms = 5) => new Promise((resolve) => setTimeout(resolve, ms));

function setup(reply: (beforeId: number | null, call: number) => TaskListPayload | Promise<TaskListPayload>) {
  const calls: Array<number | null> = [];
  const refreshed: TaskCard[] = [];
  const tracker = createDraftTaskTracker({
    fetchPage: async (beforeId) => {
      calls.push(beforeId);
      return reply(beforeId, calls.length);
    },
    onRefreshed: (next) => refreshed.push(next),
    retryDelaysMs: [5, 5],
  });
  return { tracker, calls, refreshed };
}

test("starting a draft refetches the first page once", async () => {
  const { tracker, calls, refreshed } = setup(() => page([started]));
  tracker.track([card(), card({ taskId: 3, status: "running" })]);
  tracker.event(3, "turn-start", "working");
  tracker.refresh(3);
  tracker.event(17, "mode", "working");
  assert.equal(calls.length, 0);
  tracker.event(17, "", "working");
  tracker.event(17, "message", "working");
  tracker.started(17);
  await tick();
  tracker.started(17);
  tracker.event(17, "text-delta", "working");
  await tick();
  assert.deepEqual(calls, [null]);
  assert.deepEqual(refreshed, [started]);
});

test("a draft below the first page is read from its own position", async () => {
  const { tracker, calls, refreshed } = setup((beforeId) =>
    beforeId == null ? page([card({ taskId: 90, status: "completed" })], true) : page([started]),
  );
  tracker.started(17);
  await tick();
  assert.deepEqual(calls, [null, 18]);
  assert.equal(refreshed[0].title, "写周报");
});

test("retries until the host has filled the draft in", async () => {
  const { tracker, calls, refreshed } = setup((_, call) => {
    if (call === 1) throw new Error("offline");
    return page([call === 2 ? card() : started]);
  });
  tracker.track([card()]);
  tracker.event(17, "turn-start", "working");
  await tick(60);
  assert.equal(calls.length, 3);
  assert.deepEqual(refreshed, [started]);
});

test("exhausted retries wait for an explicit refresh", async () => {
  let row = card();
  const { tracker, calls, refreshed } = setup(() => page([row]));
  tracker.track([card()]);
  tracker.event(17, "turn-start", "working");
  await tick(60);
  assert.equal(calls.length, 3);
  tracker.event(17, "text-delta", "working");
  await tick();
  assert.equal(calls.length, 3);
  row = started;
  tracker.refresh(17);
  await tick();
  assert.deepEqual(refreshed, [started]);
});

test("reset drops an in-flight refresh", async () => {
  let release: (value: TaskListPayload) => void = () => {};
  const { tracker, refreshed } = setup(() => new Promise((resolve) => (release = resolve)));
  tracker.started(17);
  tracker.reset();
  release(page([started]));
  await tick();
  assert.deepEqual(refreshed, []);
});

test("new task copy exists in both locales", () => {
  const copy: Array<[string, string, string]> = [
    ["tasklist.new", "新建任务", "New task"],
    ["tasklist.newFailed", "新建任务失败", "Couldn't create task"],
    ["task.status.draft", "未开始", "Not started"],
    ["task.draftHint", "发送第一条消息开始这个任务", "Send a message to start this task"],
  ];
  for (const [key, zh, en] of copy) {
    assert.equal(translate("zh", key), zh);
    assert.equal(translate("en", key), en);
  }
});
