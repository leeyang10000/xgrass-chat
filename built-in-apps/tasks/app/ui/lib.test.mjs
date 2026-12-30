import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { createRequire } from "node:module";

const require = createRequire(import.meta.url);
const Lib = require("./lib.js");

function snapshot(tasks, overrides = {}) {
  return {
    classes: overrides.classes ?? [
      { id: 1, name: "Research" },
      { id: 2, name: "Writing" },
    ],
    subAgents: overrides.subAgents ?? [
      { id: 4, classId: 1, name: "Reader", status: "working" },
      { id: 5, classId: 2, name: "Writer", status: "sleeping" },
    ],
    tasks,
  };
}

test("host API paths resolve beside /ui/, not beside the nested entry HTML", () => {
  const nested = "/apps/release/tasks/ui/ui/index.html";
  const shallow = "/apps/release/tasks/ui/index.html";
  assert.equal(Lib.appRootFromPath(nested), "/apps/release/tasks");
  assert.equal(Lib.hostCapabilityBase(nested, "tasks"), "/apps/release/tasks/tasks");
  assert.equal(Lib.hostFocusPath(nested), "/apps/release/tasks/focus");
  assert.equal(Lib.hostCapabilityBase(shallow, "tasks"), "/apps/release/tasks/tasks");
  assert.equal(Lib.hostFocusPath(shallow), "/apps/release/tasks/focus");
  assert.equal(
    Lib.hostCapabilityBase("/apps/dev/7/tasks/ui/ui/index.html", "tasks"),
    "/apps/dev/7/tasks/tasks",
  );
});

test("board cache round-trips a snapshot and ignores junk", () => {
  const mem = {
    data: {},
    getItem(key) {
      return Object.prototype.hasOwnProperty.call(this.data, key) ? this.data[key] : null;
    },
    setItem(key, value) {
      this.data[key] = String(value);
    },
  };
  const cache = Lib.createBoardCache({ storage: mem });
  assert.equal(cache.read(), null);
  cache.write({
    classes: [{ id: 1, name: "Research" }],
    tasks: [{ id: 9, task: "核对资料" }],
    extra: true,
  });
  const got = cache.read();
  assert.equal(got.classes[0].name, "Research");
  assert.equal(got.tasks[0].id, 9);
  assert.deepEqual(got.subAgents, []);
  mem.data["xgrass.tasks.board.v1"] = "not-json";
  assert.equal(Lib.createBoardCache({ storage: mem }).read(), null);
  assert.equal(Lib.createBoardCache({ storage: null }).read(), null);
});

test("access hash parsing, query building, truncation and progress", () => {
  assert.equal(Lib.parseAccessHash("#tasksAccess=abc123", "tasksAccess"), "abc123");
  assert.equal(
    Lib.parseAccessHash("#x=1&tasksAccess=a%2Fb&y=2", "tasksAccess"),
    "a/b",
  );
  assert.equal(Lib.parseAccessHash("#libraryAccess=nope", "tasksAccess"), "");
  assert.equal(Lib.parseAccessHash("", "tasksAccess"), "");
  assert.equal(Lib.buildQuery({ after: 0, wait: 20000 }), "?after=0&wait=20000");
  assert.equal(Lib.buildQuery({}), "");
  assert.equal(Lib.truncateText("abcdef", 4), "abc…");
  assert.equal(Lib.truncateText("abc", 4), "abc");

  const progress = Lib.progressFor([
    { id: "a", content: "one", status: "completed" },
    { id: "b", content: "two", status: "in_progress" },
    { id: "c", content: "three", status: "weird" },
    { id: "d", content: "four", status: "pending" },
  ]);
  assert.equal(progress.completed, 1);
  assert.equal(progress.total, 3);
  assert.equal(progress.unknown, 1);
  assert.equal(progress.cancelled, 0);
  assert.deepEqual(Lib.progressFor([]), {
    completed: 0, total: 0, pending: 0, inProgress: 0, cancelled: 0, unknown: 0, allCancelled: false,
  });
  assert.deepEqual(Lib.progressFor(null), {
    completed: 0, total: 0, pending: 0, inProgress: 0, cancelled: 0, unknown: 0, allCancelled: false,
  });
});

test("board columns bucket statuses, preserve real status and order ids descending", () => {
  const tasks = [
    { id: 1, classId: 1, subAgentId: 4, task: "a", status: "pending" },
    { id: 9, classId: 1, subAgentId: 4, task: "b", status: "pending" },
    { id: 2, classId: 1, subAgentId: 4, task: "c", status: "running" },
    { id: 3, classId: 1, subAgentId: 4, task: "d", status: "working" },
    { id: 4, classId: 1, subAgentId: 4, task: "e", status: "retrying" },
    { id: 5, classId: 1, subAgentId: 4, task: "f", status: "waiting_user" },
    { id: 6, classId: 1, subAgentId: 4, task: "g", status: "interrupted" },
    { id: 7, classId: 1, subAgentId: 4, task: "h", status: "completed" },
    { id: 8, classId: 1, subAgentId: 4, task: "i", status: "failed" },
    { id: 10, classId: 1, subAgentId: 4, task: "j", status: "sleeping" },
    { id: 11, classId: 1, subAgentId: 4, task: "k", status: "future_status" },
  ];
  const columns = Lib.buildBoardColumns(tasks);
  assert.deepEqual(
    columns.map((column) => column.key),
    [
      "pending",
      "running",
      "retrying",
      "waiting_user",
      "interrupted",
      "completed",
      "failed",
      "other",
    ],
  );
  const byKey = Object.fromEntries(columns.map((column) => [column.key, column]));
  assert.equal(byKey.pending.count, 2);
  assert.deepEqual(byKey.pending.tasks.map((task) => task.id), [9, 1]);
  assert.equal(byKey.running.count, 2);
  assert.deepEqual(byKey.running.tasks.map((task) => task.id), [3, 2]);
  assert.equal(byKey.retrying.count, 1);
  assert.deepEqual(byKey.retrying.tasks.map((task) => task.id), [4]);
  // Real statuses stay intact for display.
  assert.deepEqual(
    byKey.running.tasks.map((task) => task.status).sort(),
    ["running", "working"],
  );
  assert.deepEqual(byKey.retrying.tasks.map((task) => task.status), ["retrying"]);
  assert.equal(byKey.waiting_user.count, 1);
  assert.equal(byKey.interrupted.count, 1);
  assert.equal(byKey.completed.count, 1);
  assert.equal(byKey.failed.count, 1);
  assert.equal(byKey.other.count, 2);
  assert.deepEqual(byKey.other.tasks.map((task) => task.id), [11, 10]);
  assert.equal(Lib.statusBucket("working"), "running");
  assert.equal(Lib.statusBucket("retrying"), "retrying");
  assert.equal(Lib.statusBucket("sleeping"), "other");

  const noOther = Lib.buildBoardColumns([{ id: 1, status: "pending" }]);
  assert.deepEqual(
    noOther.map((column) => column.key),
    [
      "pending",
      "running",
      "retrying",
      "waiting_user",
      "interrupted",
      "completed",
      "failed",
    ],
  );
  assert.equal(noOther.find((column) => column.key === "running").count, 0);
});

test("snapshot filtering matches task text or sub-agent name, trim and ignore case", () => {
  const data = snapshot([
    {
      id: 12,
      classId: 1,
      subAgentId: 4,
      task: "核对资料 Alpha",
      status: "running",
      todos: [{ id: "a", content: "核对来源", status: "in_progress" }],
    },
    { id: 13, classId: 2, subAgentId: 5, task: "Draft report", status: "pending" },
    { id: 14, classId: 99, subAgentId: 404, task: "orphan", status: "failed" },
  ]);
  assert.equal(Lib.filterSnapshot(data, "  ").tasks.length, 3);
  assert.deepEqual(
    Lib.filterSnapshot(data, "  ALPHA ").tasks.map((task) => task.id),
    [12],
  );
  assert.deepEqual(
    Lib.filterSnapshot(data, "writer").tasks.map((task) => task.id),
    [13],
  );
  assert.deepEqual(
    Lib.filterSnapshot(data, "reader").tasks.map((task) => task.id),
    [12],
  );
  assert.equal(Lib.filterSnapshot(data, "missing").tasks.length, 0);
  assert.equal(Lib.filterSnapshot(data, "orphan").tasks.length, 1);
  // Normalized snapshot tolerates missing/odd fields.
  const empty = Lib.normalizeSnapshot({ classes: "bad" });
  assert.deepEqual(empty, { classes: [], subAgents: [], tasks: [] });
});

test("mind map handles empty input, multiple trees without overlap, centering and pruning", () => {
  const empty = Lib.layoutMindMap(snapshot([]), "");
  assert.deepEqual(empty.nodes, []);
  assert.deepEqual(empty.edges, []);
  assert.equal(empty.width, 0);
  assert.equal(empty.height, 0);

  const data = snapshot([
    {
      id: 12,
      classId: 1,
      subAgentId: 4,
      task: "核对资料 alpha",
      status: "running",
      todos: [
        { id: "a", content: "one", status: "completed" },
        { id: "b", content: "two", status: "in_progress" },
      ],
    },
    {
      id: 13,
      classId: 1,
      subAgentId: 4,
      task: "no checklist",
      status: "pending",
      todos: [],
    },
    {
      id: 14,
      classId: 2,
      subAgentId: 5,
      task: "write report",
      status: "completed",
      todos: [{ id: "c", content: "draft", status: "completed" }],
    },
  ]);
  const layout = Lib.layoutMindMap(data, "");
  assert.equal(layout.nodes.length, 2 + 2 + 3 + 3);
  // class order left to right by depth.
  const xs = {};
  layout.nodes.forEach((node) => {
    xs[node.type] = node.x;
  });
  assert.ok(xs.class < xs.subAgent);
  assert.ok(xs.subAgent < xs.task);
  assert.ok(xs.task < xs.todo);

  // Pairwise rectangles never overlap.
  for (let i = 0; i < layout.nodes.length; i += 1) {
    for (let j = i + 1; j < layout.nodes.length; j += 1) {
      const a = layout.nodes[i];
      const b = layout.nodes[j];
      const overlap =
        a.x < b.x + b.width &&
        b.x < a.x + a.width &&
        a.y < b.y + b.height &&
        b.y < a.y + a.height;
      assert.equal(overlap, false, `nodes overlap: ${a.key} vs ${b.key}`);
    }
  }

  // Parent centers are centered between their first and last children.
  const nodeByKey = Object.fromEntries(layout.nodes.map((node) => [node.key, node]));
  const task12 = nodeByKey["task:12"];
  const todoA = nodeByKey["todo:12:0"];
  const todoB = nodeByKey["todo:12:1"];
  assert.ok(Math.abs(task12.centerY - (todoA.centerY + todoB.centerY) / 2) < 0.001);
  const reader = nodeByKey["sub:1:4"];
  const tasksUnderReader = layout.nodes.filter(
    (node) => node.type === "task" && (node.id === 12 || node.id === 13),
  );
  const sorted = tasksUnderReader.slice().sort((a, b) => a.centerY - b.centerY);
  assert.ok(
    Math.abs(reader.centerY - (sorted[0].centerY + sorted[1].centerY) / 2) < 0.001,
  );
  // Class 2 subtree is a separate tree in the same vertical flow.
  const writer = nodeByKey["sub:2:5"];
  const research = nodeByKey["class:1"];
  assert.ok(writer.centerY > research.centerY);

  // Search prunes empty branches: class 2 disappears when only reader matches.
  const filtered = Lib.layoutMindMap(data, "reader");
  assert.ok(filtered.nodes.some((node) => node.type === "class" && node.id === 1));
  assert.ok(!filtered.nodes.some((node) => node.type === "class" && node.id === 2));
  assert.ok(!filtered.nodes.some((node) => node.id === 14));
  assert.ok(!filtered.nodes.some((node) => node.type === "subAgent" && node.id === 5));
  // No matches produces an empty canvas, not stale branches.
  const none = Lib.layoutMindMap(data, "nothing-matches");
  assert.deepEqual(none.nodes, []);
});

test("SSE parser handles CRLF, comments, split frames, UTF-8 text and multiple frames", () => {
  const events = [];
  const parser = Lib.createSseParser((event) => events.push(event));
  parser.push(": keepalive\r\n\r\nevent: rea");
  assert.equal(events.length, 0);
  parser.push("dy\r\ndata: {}\r\n\r\n");
  assert.equal(events.length, 1);
  assert.deepEqual(events[0], { event: "ready", data: "{}" });
  parser.push("event: changed\r\ndata: {}\r\n\r\n");
  assert.equal(events.length, 2);
  assert.deepEqual(events[1], { event: "changed", data: "{}" });
  // Chunk ending with a lone CR before the next chunk's LF.
  parser.push("data: {\"text\":\"你好\"}\r");
  assert.equal(events.length, 2);
  parser.push("\n\r\n");
  assert.equal(events.length, 3);
  assert.equal(events[2].event, "message");
  assert.equal(events[2].data, "{\"text\":\"你好\"}");
  // Multiple frames in one chunk.
  parser.push("event: ready\r\n\r\nevent: changed\r\n\r\n");
  assert.equal(events.length, 5);
  assert.equal(events[3].event, "ready");
  assert.equal(events[4].event, "changed");
  // Leftover without trailing blank line is flushed at end.
  parser.push("event: changed\ndata: {}");
  parser.flush();
  assert.equal(events.length, 6);
  assert.deepEqual(events[5], { event: "changed", data: "{}" });
});

function fakeTimers() {
  let now = 0;
  let nextId = 1;
  const timers = new Map();
  return {
    now: () => now,
    setTimeout: (fn, ms) => {
      const id = nextId;
      nextId += 1;
      timers.set(id, { fn, at: now + Math.max(0, ms) });
      return id;
    },
    clearTimeout: (id) => {
      timers.delete(id);
    },
    advance: (ms) => {
      now += ms;
      let ran = true;
      while (ran) {
        ran = false;
        const due = [...timers.entries()]
          .filter(([, timer]) => timer.at <= now)
          .sort((a, b) => a[1].at - b[1].at);
        if (due.length > 0) {
          const [id, timer] = due[0];
          timers.delete(id);
          timer.fn();
          ran = true;
        }
      }
    },
    pending: () => timers.size,
  };
}

test("board refresher debounces bursts with a max wait and keeps at most one request in flight", async () => {
  const timers = fakeTimers();
  let calls = 0;
  const resolvers = [];
  const refresher = Lib.createBoardRefresher({
    delayMs: 300,
    maxDelayMs: 1200,
    now: timers.now,
    setTimeout: timers.setTimeout,
    clearTimeout: timers.clearTimeout,
    load: () => {
      calls += 1;
      return new Promise((resolve) => resolvers.push(resolve));
    },
  });
  refresher.request();
  timers.advance(100);
  refresher.request();
  timers.advance(100);
  assert.equal(calls, 0);
  refresher.request();
  timers.advance(299);
  assert.equal(calls, 0);
  timers.advance(1);
  assert.equal(calls, 1);
  assert.equal(refresher.stats().inFlight, true);
  // Request while in flight stays dirty; completion triggers exactly one more.
  refresher.request();
  refresher.request();
  timers.advance(500);
  assert.equal(calls, 1);
  resolvers.shift()();
  await Promise.resolve();
  await Promise.resolve();
  timers.advance(1200);
  assert.equal(calls, 2);
  assert.equal(refresher.stats().maxConcurrent, 1);
  resolvers.shift()();
  await Promise.resolve();
  await Promise.resolve();
  timers.advance(5000);
  assert.equal(calls, 2);
  assert.equal(refresher.stats().maxConcurrent, 1);

  // Continuous requests cannot postpone past maxDelay.
  let kicks = 0;
  const timed = Lib.createBoardRefresher({
    delayMs: 300,
    maxDelayMs: 1200,
    now: timers.now,
    setTimeout: timers.setTimeout,
    clearTimeout: timers.clearTimeout,
    load: () => {
      kicks += 1;
      return Promise.resolve();
    },
  });
  for (let i = 0; i < 15; i += 1) {
    timed.request();
    timers.advance(100);
  }
  assert.ok(kicks >= 1, "continuous changes must still trigger a refresh by maxDelay");
  await Promise.resolve();
  await Promise.resolve();
  // Initial kick is immediate and only one request starts.
  const before = kicks;
  timed.kick();
  assert.equal(kicks, before + 1);
  timed.dispose();
  refresher.dispose();
});

test("focus coordinator dedupes seqs, rejects invalid ids, stages until active and clears on app intent", () => {
  const sent = [];
  const focus = Lib.createFocusCoordinator({ send: (message) => sent.push(message) });

  assert.equal(focus.handleFocus(null), false);
  assert.equal(focus.handleFocus({ seq: 1, kind: "task", id: "12" }), true);
  assert.equal(sent.length, 0, "inactive focus is staged, not sent");
  assert.deepEqual(focus.state().pending, { taskId: 12, focusSeq: 1 });
  // Duplicate/old seq is ignored.
  assert.equal(focus.handleFocus({ seq: 1, kind: "task", id: "13" }), false);
  assert.deepEqual(focus.state().pending, { taskId: 12, focusSeq: 1 });
  // Invalid ids advance the seq but never send or stage.
  for (const bad of ["0", "-1", "1.5", "01", "abc", "9007199254740993", 12]) {
    const seq = focus.getAfter() + 1;
    assert.equal(focus.handleFocus({ seq, kind: "task", id: bad }), true);
    assert.equal(focus.state().pending.taskId, 12, `bad id ${String(bad)}`);
  }
  // Latest staged intent wins.
  const next = focus.getAfter() + 1;
  focus.handleFocus({ seq: next, kind: "task", id: "14" });
  assert.deepEqual(focus.state().pending, {
    taskId: 14,
    focusSeq: next,
  });
  // A new app intent clears an older staged location.
  focus.handleFocus({ seq: next + 1, kind: "app", id: "release:tasks" });
  assert.equal(focus.state().pending, null);
  focus.setActive(true);
  assert.equal(sent.length, 0);

  // Active focus sends immediately with focusSeq.
  focus.setActive(false);
  focus.handleFocus({ seq: next + 2, kind: "task", id: "15" });
  assert.equal(sent.length, 0);
  focus.setActive(true);
  assert.deepEqual(sent[0], {
    type: "xgrass.openTaskPreview",
    taskId: 15,
    focusSeq: next + 2,
  });
  focus.handleFocus({ seq: next + 3, kind: "task", id: "16" });
  assert.deepEqual(sent[1], {
    type: "xgrass.openTaskPreview",
    taskId: 16,
    focusSeq: next + 3,
  });
  // Old seq ignored even while active.
  assert.equal(focus.handleFocus({ seq: next + 2, kind: "task", id: "17" }), false);
  assert.equal(sent.length, 2);

  // Manual clicks carry no focusSeq and validate positive safe integer numbers.
  assert.equal(focus.openTask(16), true);
  assert.deepEqual(sent[2], { type: "xgrass.openTaskPreview", taskId: 16 });
  for (const bad of [0, -1, 1.5, "16", Number.MAX_SAFE_INTEGER + 1, NaN, null]) {
    assert.equal(focus.openTask(bad), false);
    assert.equal(sent.length, 3);
  }
  assert.equal(Lib.taskIdNumber(12), 12);
  assert.equal(Lib.taskIdNumber(Number.MAX_SAFE_INTEGER), Number.MAX_SAFE_INTEGER);
  assert.equal(Lib.taskIdFromString("9007199254740991"), 9007199254740991);
  assert.equal(Lib.taskIdFromString("9007199254740992"), null);
});

test("tasks static UI avoids HTML injection and native EventSource, and uses the access header", () => {
  const app = readFileSync(new URL("./app.js", import.meta.url), "utf8");
  const lib = readFileSync(new URL("./lib.js", import.meta.url), "utf8");
  for (const source of [app, lib]) {
    assert.ok(!source.includes("innerHTML"), "must not assign HTML strings");
    assert.ok(!source.includes("eval("), "must not evaluate strings");
    assert.ok(!source.includes("document.write"), "must not use document.write");
    assert.ok(!source.includes("EventSource"), "native EventSource cannot send custom headers");
    assert.ok(!/https?:\/\/(?!www\.w3\.org\/2000\/svg)/.test(source), "no CDN or third-party URLs");
  }
  assert.ok(app.includes("x-tasks-access"));
  assert.ok(app.includes("tasksAccess"));
  assert.ok(app.includes("getReader"));
  assert.ok(app.includes("createElementNS"));
  assert.ok(app.includes('fetch(apiBase + "/board"'));
  assert.ok(app.includes('fetch(apiBase + "/events"'));
  assert.ok(app.includes("window.parent.postMessage"));
  assert.ok(app.includes("event.source === window.parent"));
  assert.ok(!app.includes('postMessage(message, "*")'));
  assert.ok(lib.includes("xgrass.tasksActive"));
  assert.ok(lib.includes("xgrass.tasksReady"));
  assert.ok(app.includes("xgrass.openTaskPreview"));
  assert.ok(app.includes("xgrassTasksNative"));
});

test("tasks active payload parsing is strict for native JSON strings and objects", () => {
  assert.deepEqual(Lib.parseTasksActivePayload('{"type":"xgrass.tasksActive","active":true}'), {
    type: "xgrass.tasksActive",
    active: true,
  });
  assert.deepEqual(Lib.parseTasksActivePayload({ type: "xgrass.tasksActive", active: false }), {
    type: "xgrass.tasksActive",
    active: false,
  });
  for (const bad of [
    "not json",
    "[]",
    "null",
    null,
    { type: "xgrass.tasksActive" },
    { type: "xgrass.tasksActive", active: "true" },
    { type: "xgrass.tasksActive", active: 1 },
    { type: "other", active: true },
    [],
  ]) {
    assert.equal(Lib.parseTasksActivePayload(bad), null);
  }
});

test("preview message validation rejects strings, floats, negatives and unsafe values", () => {
  assert.equal(Lib.validatePreviewMessage({ type: "xgrass.openTaskPreview", taskId: 5 }), true);
  assert.equal(
    Lib.validatePreviewMessage({ type: "xgrass.openTaskPreview", taskId: 5, focusSeq: 3 }),
    true,
  );
  for (const bad of [
    null,
    [],
    { type: "other", taskId: 5 },
    { type: "xgrass.openTaskPreview", taskId: "5" },
    { type: "xgrass.openTaskPreview", taskId: 0 },
    { type: "xgrass.openTaskPreview", taskId: -1 },
    { type: "xgrass.openTaskPreview", taskId: 1.5 },
    { type: "xgrass.openTaskPreview", taskId: Number.MAX_SAFE_INTEGER + 1 },
    { type: "xgrass.openTaskPreview", taskId: 5, focusSeq: 0 },
    { type: "xgrass.openTaskPreview", taskId: 5, focusSeq: "1" },
  ]) {
    assert.equal(Lib.validatePreviewMessage(bad), false);
  }
});

test("desktop parent handshake locks exact origin, rejects source/origin changes and flushes one pending preview", () => {
  const sent = [];
  const handshake = Lib.createParentHandshake({
    send: (message, origin) => sent.push({ message, origin }),
  });
  const preview = { type: "xgrass.openTaskPreview", taskId: 7 };
  // Before handshake, last valid preview is buffered and never sent with "*".
  assert.equal(handshake.post({ type: "xgrass.openTaskPreview", taskId: 1 }), false);
  assert.equal(handshake.post(preview), false);
  assert.equal(sent.length, 0);
  // Wrong source is rejected.
  assert.equal(
    handshake.receive({ sourceOk: false, origin: "https://node.example", data: { type: "xgrass.tasksActive", active: true } }),
    null,
  );
  // Opaque / empty origins are rejected.
  for (const origin of ["", "null", null]) {
    assert.equal(
      handshake.receive({ sourceOk: true, origin, data: { type: "xgrass.tasksActive", active: true } }),
      null,
    );
  }
  const first = handshake.receive({
    sourceOk: true,
    origin: "https://node.example:8443",
    data: { type: "xgrass.tasksActive", active: false },
  });
  assert.equal(first.origin, "https://node.example:8443");
  assert.equal(first.active, false);
  assert.equal(sent.length, 0, "inactive handshake must not flush");
  // A different origin from the same parent is rejected and does not change state.
  assert.equal(
    handshake.receive({
      sourceOk: true,
      origin: "https://evil.example",
      data: { type: "xgrass.tasksActive", active: true },
    }),
    null,
  );
  assert.equal(handshake.state().active, false);
  const active = handshake.receive({
    sourceOk: true,
    origin: "https://node.example:8443",
    data: { type: "xgrass.tasksActive", active: true },
  });
  assert.equal(active.flushed, true);
  assert.deepEqual(sent, [{ message: preview, origin: "https://node.example:8443" }]);
  // Next preview sends immediately to the locked exact origin; invalid drops.
  assert.equal(handshake.post({ type: "xgrass.openTaskPreview", taskId: 8 }), true);
  assert.equal(handshake.post({ type: "xgrass.openTaskPreview", taskId: "8" }), false);
  assert.deepEqual(sent[1], {
    message: { type: "xgrass.openTaskPreview", taskId: 8 },
    origin: "https://node.example:8443",
  });
  handshake.reset();
  assert.equal(handshake.state().parentOrigin, null);
});

test("native bridge installs onmessage before ready, replies active and buffers preview until active", () => {
  const posted = [];
  let onmessage = null;
  const bridge = {
    postMessage: (text) => posted.push(JSON.parse(text)),
    set onmessage(handler) { onmessage = handler; },
    get onmessage() { return onmessage; },
  };
  const activeChanges = [];
  const channel = Lib.createNativeBridgeChannel({
    bridge,
    postMessage: (message) => bridge.postMessage(JSON.stringify(message)),
  });
  assert.equal(channel.install((active) => activeChanges.push(active)), true);
  assert.equal(typeof bridge.onmessage, "function", "onmessage installed before ready");
  assert.deepEqual(posted[0], { type: "xgrass.tasksReady" });
  // Preview before active is buffered.
  assert.equal(channel.send({ type: "xgrass.openTaskPreview", taskId: 9, focusSeq: 2 }), false);
  assert.equal(posted.length, 1);
  // Invalid native messages are ignored.
  for (const bad of ["{", '{"type":"xgrass.tasksActive","active":"yes"}', "[]", '{"type":"other"}']) {
    bridge.onmessage({ data: bad });
  }
  assert.equal(activeChanges.length, 0);
  bridge.onmessage({ data: '{"type":"xgrass.tasksActive","active":false}' });
  assert.deepEqual(activeChanges, [false]);
  assert.equal(posted.length, 1);
  bridge.onmessage({ data: '{"type":"xgrass.tasksActive","active":true}' });
  assert.deepEqual(activeChanges, [false, true]);
  assert.deepEqual(posted[1], { type: "xgrass.openTaskPreview", taskId: 9, focusSeq: 2 });
  // Invalid preview is dropped even while active.
  assert.equal(channel.send({ type: "xgrass.openTaskPreview", taskId: 0 }), false);
  assert.equal(posted.length, 2);
  assert.equal(channel.send({ type: "xgrass.openTaskPreview", taskId: 10 }), true);
  assert.deepEqual(posted[2], { type: "xgrass.openTaskPreview", taskId: 10 });
  channel.dispose();
  assert.equal(bridge.onmessage, null);
});


test("task list filters search id content worker role and checklist, and sort by updated time", () => {
  const data = snapshot([
    {
      id: 12, classId: 1, subAgentId: 4, task: "核对资料 Alpha", status: "running",
      updatedAt: "2026-01-01T00:00:00Z", deliveryCount: 2,
      todos: [{ id: "a", content: "核对引用来源", status: "in_progress" }],
    },
    {
      id: 13, classId: 2, subAgentId: 5, task: "Draft report", status: "completed",
      updatedAt: "2026-01-02T00:00:00Z", deliveryCount: 0, summary: "交付报告",
      todos: [{ id: "b", content: "完成初稿", status: "completed" }],
    },
    { id: 14, classId: 99, subAgentId: 404, task: "orphan", status: "failed", updatedAt: "2026-01-01T00:00:00Z" },
  ]);
  assert.deepEqual(Lib.filterSnapshot(data, "核对引用").tasks.map((task) => task.id), [12]);
  assert.deepEqual(Lib.filterSnapshot(data, "#13").tasks.map((task) => task.id), [13]);
  assert.deepEqual(Lib.filterSnapshot(data, "Writer").tasks.map((task) => task.id), [13]);
  assert.deepEqual(Lib.filterSnapshot(data, "Research").tasks.map((task) => task.id), [12]);
  assert.deepEqual(Lib.filterSnapshot(data, "", { hasDeliveries: true }).tasks.map((task) => task.id), [12]);
  assert.deepEqual(Lib.filterSnapshot(data, "", { status: "active" }).tasks.map((task) => task.id), [12]);
  assert.deepEqual(Lib.filterSnapshot(data, "", { executor: "5" }).tasks.map((task) => task.id), [13]);
  const sorted = Lib.filterSnapshot(data, "");
  assert.deepEqual(sorted.tasks.map((task) => task.id), [13, 14, 12]);
  assert.equal(Lib.taskTitle(data.tasks[0]), "核对资料 Alpha");
  assert.equal(Lib.taskTitle({ task: "第一行\n第二行" }), "第一行");
  assert.equal(Lib.taskTitle({ title: "明确标题", task: "正文" }), "明确标题");
  const counts = Lib.statusCounts(data.tasks);
  assert.equal(counts.all, 3);
  assert.equal(counts.active, 1);
  assert.equal(counts.completed, 1);
  assert.equal(counts.failed, 1);
});

test("checklist preview keeps the in-progress item visible after three items and expands in original order", () => {
  const todos = [
    { id: "1", content: "one", status: "completed" },
    { id: "2", content: "two", status: "cancelled" },
    { id: "3", content: "three", status: "pending" },
    { id: "4", content: "four", status: "in_progress" },
    { id: "5", content: "five", status: "pending" },
  ];
  const visible = Lib.visibleTodos(todos, false, 3);
  assert.deepEqual(visible.map((item) => item.id), ["1", "2", "4"]);
  assert.equal(Lib.currentTodo(todos).item.content, "four");
  assert.equal(Lib.currentTodo(todos).next, false);
  assert.deepEqual(Lib.visibleTodos(todos, true, 3).map((item) => item.id), ["1", "2", "3", "4", "5"]);
  const noActive = [
    { id: "a", content: "done", status: "completed" },
    { id: "b", content: "later", status: "pending" },
  ];
  const next = Lib.currentTodo(noActive);
  assert.equal(next.next, true);
  assert.equal(next.item.content, "later");
  // No unknown statuses count as completed; all cancelled never render 0/0.
  const cancelled = Lib.progressFor([
    { id: "a", content: "a", status: "cancelled" },
    { id: "b", content: "b", status: "cancelled" },
  ]);
  assert.equal(cancelled.total, 0);
  assert.equal(cancelled.cancelled, 2);
  assert.equal(cancelled.allCancelled, true);
});

test("mind map task nodes include checklist progress counts", () => {
  const layout = Lib.layoutMindMap(snapshot([
    {
      id: 12, classId: 1, subAgentId: 4, task: "核对资料", status: "running",
      todos: [
        { id: "a", content: "one", status: "completed" },
        { id: "b", content: "two", status: "in_progress" },
        { id: "c", content: "three", status: "cancelled" },
        { id: "d", content: "four", status: "completed" },
      ],
    },
  ]), "");
  const taskNode = layout.nodes.find((node) => node.type === "task");
  assert.equal(taskNode.progressText, " · 2/3");
  assert.ok(layout.nodes.some((node) => node.type === "todo"));
});

test("task status and checklist progress stay independent across edge cases", () => {
  const allDone = Lib.progressFor([
    { status: "completed" }, { status: "completed" }, { status: "completed" },
    { status: "completed" }, { status: "completed" },
  ]);
  assert.equal(allDone.completed, 5);
  assert.equal(allDone.total, 5);
  // Task is still running even though every checklist item is done.
  assert.equal(Lib.statusBucket("running"), "running");
  // A completed task with unfinished checklist items is still completed.
  const stillPending = Lib.progressFor([{ status: "completed" }, { status: "pending" }]);
  assert.equal(stillPending.completed, 1);
  assert.equal(stillPending.total, 2);
  assert.equal(Lib.statusBucket("completed"), "completed");
  // Failed with no files and waiting user keep their task status; progress
  // absence never implies completion.
  const empty = Lib.progressFor([]);
  assert.equal(empty.total, 0);
  assert.equal(empty.allCancelled, false);
  assert.equal(Lib.statusBucket("failed"), "failed");
  assert.equal(Lib.statusBucket("waiting_user"), "waiting_user");
  assert.equal(Lib.taskErrorLine({ error: "boom" }), "boom");
  assert.equal(Lib.taskSummaryLine({ summary: "done" }), "done");
  assert.equal(Lib.taskSummaryLine({ error: "boom" }), "");
});
