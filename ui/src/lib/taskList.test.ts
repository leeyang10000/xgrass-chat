import test from "node:test";
import assert from "node:assert/strict";
import {
  DEFAULT_TASK_SIDEBAR_WIDTH,
  MAX_TASK_SIDEBAR_WIDTH,
  MIN_TASK_SIDEBAR_WIDTH,
  applyTaskListEvent,
  clampTaskSidebarWidth,
  parseNewTaskPayload,
  refreshStartedTaskCard,
  detectTaskSidebarOpen,
  filterTaskCards,
  taskSidebarDragMax,
  latestTaskCards,
  mergeTaskCards,
  nearTaskListBottom,
  normalizeTaskSidebarWidth,
  parseTaskListPayload,
  patchTaskCard,
  saveTaskSidebarOpen,
  taskListNeedsFill,
  taskListShouldPage,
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

function card(
  taskId: number,
  status: string,
  extra: Partial<import("../types.ts").TaskCard> = {},
): import("../types.ts").TaskCard {
  return {
    taskId,
    subAgentId: 1,
    subAgentName: "worker",
    classId: 1,
    className: "general",
    task: `task ${taskId}`,
    status,
    ...extra,
  };
}

test("merge task cards overlays live rows onto a fetched page", () => {
  const page = [card(8, "completed"), card(3, "running", { createdAt: "2026-12-29T01:00:00.000Z" })];
  const live = [card(3, "waiting_user"), card(11, "running")];
  const merged = mergeTaskCards(page, live);
  assert.deepEqual(
    merged.map((item) => [item.taskId, item.status, item.createdAt]),
    [
      [11, "running", undefined],
      [8, "completed", undefined],
      [3, "waiting_user", "2026-12-29T01:00:00.000Z"],
    ],
  );
});

test("patch task card updates a loaded row and ignores unknown ids", () => {
  const tasks = [card(8, "running"), card(3, "completed")];
  assert.equal(patchTaskCard(tasks, 8, { status: "completed" })[0].status, "completed");
  assert.equal(patchTaskCard(tasks, 99, { status: "failed" }), tasks);
});

test("parse task list payload keeps paging cursors", () => {
  const page = parseTaskListPayload({
    tasks: [
      {
        taskId: 12,
        subAgentId: 2,
        subAgentName: "weather",
        classId: 1,
        className: "general",
        task: "查天气",
        title: "天气",
        status: "completed",
        createdAt: "2026-12-28T02:00:00.000Z",
      },
    ],
    hasMore: true,
    beforeId: 12,
    total: 41,
  });
  assert.equal(page.tasks[0]?.taskId, 12);
  assert.equal(page.tasks[0]?.title, "天气");
  assert.equal(page.hasMore, true);
  assert.equal(page.beforeId, 12);
  assert.equal(page.total, 41);
  assert.deepEqual(parseTaskListPayload(null), {
    tasks: [],
    hasMore: false,
    beforeId: null,
    total: 0,
  });
});

test("task list fill and bottom slack match the sidebar scroller", () => {
  assert.equal(
    taskListNeedsFill({ clientHeight: 400, scrollHeight: 200 }),
    true,
  );
  assert.equal(
    taskListNeedsFill({ clientHeight: 400, scrollHeight: 800 }),
    false,
  );
  assert.equal(
    nearTaskListBottom({ scrollTop: 320, clientHeight: 400, scrollHeight: 800 }),
    true,
  );
  assert.equal(
    nearTaskListBottom({ scrollTop: 0, clientHeight: 400, scrollHeight: 800 }),
    false,
  );
  assert.equal(
    taskListShouldPage({ scrollTop: 0, clientHeight: 400, scrollHeight: 200 }),
    true,
  );
  assert.equal(
    taskListShouldPage({ scrollTop: 320, clientHeight: 400, scrollHeight: 800 }),
    true,
  );
  assert.equal(
    taskListShouldPage({ scrollTop: 0, clientHeight: 400, scrollHeight: 800 }),
    false,
  );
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
  assert.equal(taskSidebarDragMax(240, 280), MIN_TASK_SIDEBAR_WIDTH);
  assert.equal(taskSidebarDragMax(1200, 280), MAX_TASK_SIDEBAR_WIDTH);
  assert.equal(taskSidebarDragMax(600, 280), 320);
  assert.equal(taskSidebarDragMax(0, 280), MIN_TASK_SIDEBAR_WIDTH);
  assert.equal(taskSidebarWidthForKey(240, "ArrowRight"), 256);
  assert.equal(taskSidebarWidthForKey(240, "ArrowLeft"), 224);
  assert.equal(taskSidebarWidthForKey(200, "Home"), MIN_TASK_SIDEBAR_WIDTH);
  assert.equal(taskSidebarWidthForKey(200, "End"), MAX_TASK_SIDEBAR_WIDTH);
  assert.equal(taskSidebarWidthForKey(240, "Tab"), null);
});

test("task sidebar stays closed until the user opens it", () => {
  const store = new Map<string, string>();
  const storage = {
    getItem(key: string) {
      return store.get(key) ?? null;
    },
    setItem(key: string, value: string) {
      store.set(key, value);
    },
  };
  const previous = (globalThis as { localStorage?: unknown }).localStorage;
  Object.defineProperty(globalThis, "localStorage", {
    configurable: true,
    value: storage,
  });
  try {
    assert.equal(detectTaskSidebarOpen(), false);
    saveTaskSidebarOpen(true);
    assert.equal(detectTaskSidebarOpen(), true);
    saveTaskSidebarOpen(false);
    assert.equal(detectTaskSidebarOpen(), false);
  } finally {
    if (previous === undefined) {
      Reflect.deleteProperty(globalThis, "localStorage");
    } else {
      Object.defineProperty(globalThis, "localStorage", {
        configurable: true,
        value: previous,
      });
    }
  }
});

const draftRecord = {
  taskId: 17,
  sessionId: null,
  subAgentId: 3,
  subAgentName: "task",
  classId: 1,
  className: "worker",
  task: "",
  title: "新任务",
  status: "draft",
  createdAt: "2027-01-03T00:00:00Z",
};

function draftCard(overrides: Record<string, unknown> = {}) {
  return parseTaskListPayload({ tasks: [{ ...draftRecord, ...overrides }] }).tasks[0];
}

test("task list keeps drafts with empty text and no session", () => {
  const page = parseTaskListPayload({
    tasks: [
      draftRecord,
      { taskId: 16, sessionId: null, subAgentId: null, subAgentName: null, task: null, status: "draft" },
      { task: "no id" },
    ],
  });
  assert.deepEqual(page.tasks.map((task) => task.taskId), [17, 16]);
  assert.equal(page.tasks[0].task, "");
  assert.equal(page.tasks[0].sessionId, null);
  assert.equal(page.tasks[0].status, "draft");
  assert.equal(page.tasks[1].subAgentId, 0);
  assert.equal(page.tasks[1].subAgentName, "");
  assert.equal(page.tasks[1].task, "");
  assert.equal(
    filterTaskCards(page.tasks, "未开始", () => "未开始").length,
    2,
  );
});

test("new task responses parse and failures throw", () => {
  const created = parseNewTaskPayload({ ok: true, taskId: 17, reused: true, task: draftRecord });
  assert.equal(created.taskId, 17);
  assert.equal(created.reused, true);
  assert.equal(created.task.title, "新任务");
  const bare = parseNewTaskPayload({ ok: true, taskId: 5 }, "New task");
  assert.equal(bare.reused, false);
  assert.equal(bare.task.status, "draft");
  assert.equal(bare.task.title, "New task");
  assert.throws(() => parseNewTaskPayload({ ok: false, error: "no class" }), /no class/);
  for (const raw of [null, [], {}, { ok: true }, { ok: true, taskId: "x" }, { taskId: 3 }]) {
    assert.throws(() => parseNewTaskPayload(raw), String(JSON.stringify(raw)));
  }
});

test("reusing a draft merges one row and never revives a started task", () => {
  const once = mergeTaskCards([draftCard({ taskId: 9, status: "completed" })], [draftCard()]);
  const twice = mergeTaskCards(once, [draftCard()]);
  assert.deepEqual(twice.map((task) => task.taskId), [17, 9]);
  const started = draftCard({ status: "running", task: "go", title: "go" });
  assert.equal(mergeTaskCards([started], [draftCard()])[0].status, "running");
  assert.equal(mergeTaskCards([draftCard()], [started])[0].title, "go");
});

test("live events move a draft row to working but ignore mode switches", () => {
  const rows = [draftCard()];
  assert.equal(applyTaskListEvent(rows, 17, "mode", { status: "working" }), rows);
  const live = applyTaskListEvent(rows, 17, "turn-start", { status: "working" });
  assert.equal(live[0].status, "working");
  assert.equal(applyTaskListEvent(live, 17, "mode", { status: "draft" })[0].status, "working");
  assert.equal(applyTaskListEvent(live, 17, "turn-end", { status: "sleeping" })[0].status, "sleeping");
});

test("refreshing a started draft adopts its title and keeps live status", () => {
  const fresh = draftCard({ status: "running", task: "写周报\n附数据", title: "写周报", sessionId: "s1" });
  const rows = [draftCard()];
  assert.equal(refreshStartedTaskCard(rows, draftCard()), rows);
  const [row] = refreshStartedTaskCard(rows, fresh);
  assert.equal(row.title, "写周报");
  assert.equal(row.task, "写周报\n附数据");
  assert.equal(row.sessionId, "s1");
  assert.equal(row.status, "running");
  const settled = refreshStartedTaskCard([draftCard({ status: "completed" })], fresh);
  assert.equal(settled[0].status, "completed");
  assert.equal(settled[0].title, "写周报");
  assert.equal(refreshStartedTaskCard([], fresh)[0].taskId, 17);
});
