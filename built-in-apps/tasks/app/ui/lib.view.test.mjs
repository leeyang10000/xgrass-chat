import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { createRequire } from "node:module";

const require = createRequire(import.meta.url);
const Lib = require("./lib.js");
const read = (file) => readFileSync(new URL(file, import.meta.url), "utf8");

// Local wall-clock helpers keep the day-boundary tests independent of the host timezone.
const NOW = new Date(2026, 11, 27, 15, 0, 0).getTime();
const at = (h, m = 0, dayOffset = 0) => new Date(2026, 11, 27 + dayOffset, h, m, 0).toISOString();

function todo(id, status, content = `step ${id}`) {
  return { id: String(id), content, status };
}

function board() {
  return {
    classes: [{ id: 1, name: "Research" }, { id: 2, name: "Writing" }],
    subAgents: [
      { id: 4, classId: 1, name: "Reader", status: "working" },
      { id: 5, classId: 2, name: "Code Writer", status: "sleeping" },
    ],
    tasks: [
      { id: 1, classId: 1, subAgentId: 4, task: "Need answer", status: "waiting_user", updatedAt: at(14, 55) },
      {
        id: 2, classId: 1, subAgentId: 4, task: "Collect sources", status: "running", updatedAt: at(14, 58),
        todos: [todo(1, "completed"), todo(2, "in_progress", "read paper"), todo(3, "pending")],
      },
      { id: 3, classId: 1, subAgentId: 4, task: "Index files", status: "working", updatedAt: at(10) },
      { id: 4, classId: 1, subAgentId: 4, task: "Retry upload", status: "retrying", updatedAt: at(9) },
      { id: 5, classId: 1, subAgentId: 4, task: "Cut off", status: "interrupted", updatedAt: at(8) },
      { id: 6, classId: 2, subAgentId: 5, task: "Write draft", status: "failed", updatedAt: at(7), error: "boom", deliveryCount: 0 },
      { id: 7, classId: 2, subAgentId: 5, task: "Ship report", status: "completed", updatedAt: at(6), deliveryCount: 2, summary: "all good" },
      { id: 8, classId: 2, subAgentId: 5, task: "Old report", status: "completed", updatedAt: at(23, 0, -1), deliveryCount: 1 },
      { id: 9, classId: 2, subAgentId: 5, task: "Queued", status: "pending", updatedAt: at(5) },
      { id: 10, classId: 2, subAgentId: 5, task: "Odd", status: "sleeping", updatedAt: at(4) },
    ],
  };
}

const ids = (tasks) => tasks.map((task) => task.id);

test("smart group counts: completed only counts today, unknown statuses only appear in all", () => {
  const counts = Lib.groupCounts(board(), { now: NOW });
  assert.deepEqual(counts, { needs_you: 1, running: 2, retry: 2, failed: 1, done_today: 1, all: 10 });
  assert.deepEqual(Lib.SMART_GROUPS, ["needs_you", "running", "retry", "failed", "done_today", "all"]);
  assert.equal(Lib.taskInGroup({ status: "sleeping" }, "all", NOW), true);
  for (const group of ["needs_you", "running", "retry", "failed", "done_today"]) {
    assert.equal(Lib.taskInGroup({ status: "sleeping", updatedAt: at(14) }, group, NOW), false, group);
  }
  // Missing or garbage timestamps never count as completed today.
  assert.equal(Lib.taskInGroup({ status: "completed" }, "done_today", NOW), false);
  assert.equal(Lib.taskInGroup({ status: "completed", updatedAt: "nope" }, "done_today", NOW), false);
  assert.equal(Lib.taskInGroup(null, "all", NOW), false);
});

test("counts follow the active chips and text so badges match the visible list", () => {
  const counts = Lib.groupCounts(board(), { now: NOW, chips: [{ key: "worker", value: "reader" }] });
  assert.deepEqual(counts, { needs_you: 1, running: 2, retry: 2, failed: 0, done_today: 0, all: 5 });
  assert.equal(Lib.groupCounts(board(), { now: NOW, text: "boom" }).failed, 1);
});

test("default group is needs-you, then running, then all when something exists", () => {
  assert.equal(Lib.defaultGroup({ needs_you: 2, running: 5, all: 9 }), "needs_you");
  assert.equal(Lib.defaultGroup({ needs_you: 0, running: 3, all: 9 }), "running");
  assert.equal(Lib.defaultGroup({ needs_you: 0, running: 0, all: 9 }), "all");
  assert.equal(Lib.defaultGroup({ needs_you: 0, running: 0, all: 0 }), "running");
  assert.equal(Lib.defaultGroup(null), "running");
});

test("time sections: just now, today, earlier, with invalid times falling to earlier", () => {
  assert.equal(Lib.timeSection(at(14, 55), NOW), "just");
  assert.equal(Lib.timeSection(at(14, 50), NOW), "just");
  assert.equal(Lib.timeSection(at(14, 49), NOW), "today");
  assert.equal(Lib.timeSection(at(0, 1), NOW), "today");
  assert.equal(Lib.timeSection(at(23, 59, -1), NOW), "earlier");
  assert.equal(Lib.timeSection("garbage", NOW), "earlier");
  assert.equal(Lib.timeSection(undefined, NOW), "earlier");
  // A timestamp slightly in the future (clock skew) still reads as just now.
  assert.equal(Lib.timeSection(at(15, 2), NOW), "just");

  const sorted = Lib.selectTasks(board(), { group: "all", now: NOW });
  const sections = Lib.sectionize(sorted, NOW);
  assert.deepEqual(sections.map((s) => s.key), ["just", "today", "earlier"]);
  assert.deepEqual(ids(sections[0].tasks), [2, 1]);
  assert.deepEqual(ids(sections[2].tasks), [8]);
  assert.deepEqual(Lib.sectionize([], NOW), []);
  // Empty sections are dropped.
  assert.deepEqual(Lib.sectionize([{ id: 1, updatedAt: at(1) }], NOW).map((s) => s.key), ["today"]);
});

test("filter syntax turns key:value tokens into chips and keeps the rest as text", () => {
  const parsed = Lib.parseFilterInput('status:failed worker:"Code Reader" has:files retry status:waiting status:bogus status:FAILED');
  assert.deepEqual(parsed.chips, [
    { key: "status", value: "failed" },
    { key: "worker", value: "Code Reader" },
    { key: "has", value: "deliveries" },
    { key: "status", value: "waiting_user" },
  ]);
  assert.equal(parsed.text, "retry status:bogus");
  assert.deepEqual(Lib.parseFilterInput(""), { chips: [], text: "" });
  assert.deepEqual(Lib.parseFilterInput(null), { chips: [], text: "" });
  assert.deepEqual(Lib.parseFilterInput("role:Research").chips, [{ key: "role", value: "Research" }]);
  // Empty value or unknown key stays text.
  assert.equal(Lib.parseFilterInput("status:").text, "status:");
  assert.equal(Lib.parseFilterInput("color:red").text, "color:red");
  assert.equal(Lib.normalizeStatusFilter("Done"), "completed");
  assert.equal(Lib.normalizeStatusFilter("nope"), "");
});

test("chips add and remove without duplicates", () => {
  let chips = Lib.addChip([], { key: "status", value: "failed" });
  chips = Lib.addChip(chips, { key: "status", value: "FAILED" });
  chips = Lib.addChip(chips, { key: "bogus", value: "x" });
  chips = Lib.addChip(chips, { key: "has", value: "" });
  assert.deepEqual(chips, [{ key: "status", value: "failed" }]);
  assert.deepEqual(Lib.removeChip(chips, { key: "status", value: "failed" }), []);
  assert.equal(chips.length, 1, "removeChip must not mutate");
});

test("selectTasks combines group, chips (OR within key, AND across keys) and text terms", () => {
  const data = board();
  assert.deepEqual(ids(Lib.selectTasks(data, { group: "all", now: NOW, chips: [{ key: "worker", value: "writer" }] })), [6, 7, 9, 10, 8]);
  assert.deepEqual(ids(Lib.selectTasks(data, { group: "all", now: NOW, chips: [{ key: "status", value: "active" }] })), [2, 3, 4]);
  assert.deepEqual(ids(Lib.selectTasks(data, { group: "all", now: NOW, chips: [{ key: "status", value: "failed" }, { key: "status", value: "waiting_user" }] })), [1, 6]);
  assert.deepEqual(ids(Lib.selectTasks(data, { group: "all", now: NOW, chips: [{ key: "has", value: "deliveries" }] })), [7, 8]);
  assert.deepEqual(ids(Lib.selectTasks(data, { group: "all", now: NOW, chips: [{ key: "has", value: "error" }] })), [6]);
  assert.deepEqual(ids(Lib.selectTasks(data, { group: "all", now: NOW, chips: [{ key: "has", value: "todos" }] })), [2]);
  assert.deepEqual(ids(Lib.selectTasks(data, { group: "all", now: NOW, chips: [{ key: "status", value: "failed" }, { key: "has", value: "deliveries" }] })), []);
  assert.deepEqual(ids(Lib.selectTasks(data, { group: "all", now: NOW, chips: [{ key: "role", value: "research" }] })), [2, 1, 3, 4, 5]);
  assert.deepEqual(ids(Lib.selectTasks(data, { group: "all", now: NOW, text: "boom" })), [6]);
  assert.deepEqual(ids(Lib.selectTasks(data, { group: "all", now: NOW, text: "#7" })), [7]);
  assert.deepEqual(ids(Lib.selectTasks(data, { group: "all", now: NOW, text: "READ paper" })), [2]);
  assert.deepEqual(ids(Lib.selectTasks(data, { group: "failed", now: NOW, text: "report" })), []);
  assert.deepEqual(ids(Lib.selectTasks(data, { group: "done_today", now: NOW })), [7]);
  assert.deepEqual(ids(Lib.selectTasks(null, { group: "all", now: NOW })), []);
  // Worker chips also match by numeric sub-agent id.
  assert.deepEqual(ids(Lib.selectTasks(data, { group: "all", now: NOW, chips: [{ key: "worker", value: "4" }] })).length, 5);
});

test("worker options are unique, counted and ordered by load then name", () => {
  const options = Lib.workerOptions(board());
  assert.deepEqual(options.map((o) => [o.id, o.name, o.count]), [[5, "Code Writer", 5], [4, "Reader", 5]]);
  assert.deepEqual(Lib.workerOptions({}), []);
});

test("list keyboard navigation clamps, supports Home/End/Page keys and tolerates empty lists", () => {
  assert.equal(Lib.moveIndex(-1, 0, "ArrowDown"), -1);
  assert.equal(Lib.moveIndex(-1, 5, "ArrowDown"), 0);
  assert.equal(Lib.moveIndex(-1, 5, "ArrowUp"), 0);
  assert.equal(Lib.moveIndex(0, 5, "ArrowUp"), 0);
  assert.equal(Lib.moveIndex(2, 5, "ArrowDown"), 3);
  assert.equal(Lib.moveIndex(4, 5, "ArrowDown"), 4);
  assert.equal(Lib.moveIndex(3, 5, "Home"), 0);
  assert.equal(Lib.moveIndex(1, 5, "End"), 4);
  assert.equal(Lib.moveIndex(1, 30, "PageDown", 10), 11);
  assert.equal(Lib.moveIndex(25, 30, "PageDown", 10), 29);
  assert.equal(Lib.moveIndex(3, 30, "PageUp", 10), 0);
  assert.equal(Lib.moveIndex(7, 30, "x"), 7);
  assert.equal(Lib.moveIndex(99, 5, "ArrowUp"), 0, "stale index recovers");
});

test("board grid navigation moves between columns, skipping empty ones", () => {
  const counts = [2, 0, 3, 0];
  assert.deepEqual(Lib.gridMove(counts, -1, 0, "ArrowDown"), { col: 0, row: 0 });
  assert.deepEqual(Lib.gridMove(counts, 0, 1, "ArrowRight"), { col: 2, row: 1 });
  assert.deepEqual(Lib.gridMove(counts, 2, 2, "ArrowLeft"), { col: 0, row: 1 });
  assert.deepEqual(Lib.gridMove(counts, 2, 2, "ArrowRight"), { col: 2, row: 2 });
  assert.deepEqual(Lib.gridMove(counts, 2, 0, "End"), { col: 2, row: 2 });
  assert.deepEqual(Lib.gridMove(counts, 2, 2, "Home"), { col: 2, row: 0 });
  assert.deepEqual(Lib.gridMove(counts, 0, 0, "ArrowUp"), { col: 0, row: 0 });
  assert.equal(Lib.gridMove([0, 0], 0, 0, "ArrowDown"), null);
  assert.equal(Lib.gridMove(null, 0, 0, "ArrowDown"), null);
});

test("step line explains what each state is doing and never invents progress", () => {
  const running = { status: "running", todos: [todo(1, "completed"), todo(2, "in_progress", "read paper")] };
  assert.deepEqual(Lib.stepLine(running), { kind: "current", text: "read paper" });
  const queued = { status: "running", todos: [todo(1, "completed"), todo(2, "pending", "next one")] };
  assert.deepEqual(Lib.stepLine(queued), { kind: "next", text: "next one" });
  assert.equal(Lib.stepLine({ status: "running", todos: [] }).kind, "none");
  assert.equal(Lib.stepLine({ status: "waiting_user", todos: [] }).kind, "needs_reply");
  assert.deepEqual(Lib.stepLine({ status: "completed", summary: "  done!  " }), { kind: "summary", text: "done!" });
  assert.equal(Lib.stepLine({ status: "completed", title: "only title" }).kind, "none");
  assert.deepEqual(Lib.stepLine({ status: "failed", error: "boom" }), { kind: "error", text: "boom" });
  const failed = { status: "failed", todos: [todo(1, "completed", "a"), todo(2, "pending", "b"), todo(3, "cancelled", "c")] };
  assert.deepEqual(Lib.stepLine(failed), { kind: "last", text: "a" });
  assert.equal(Lib.stepLine({ status: "sleeping" }).kind, "none");
  assert.equal(Lib.stepLine(null).kind, "none");
});

test("checklist notice distinguishes cleared, invalid, partial, unreadable and empty", () => {
  assert.equal(Lib.todosNotice({ todosState: "cleared", todos: [] }), "cleared");
  assert.equal(Lib.todosNotice({ todosState: "invalid", todos: [] }), "invalid");
  assert.equal(Lib.todosNotice({ todosState: "unavailable", todos: [] }), "unavailable");
  assert.equal(Lib.todosNotice({ todosState: "partial", todos: [todo(1, "pending")] }), "partial");
  assert.equal(Lib.todosNotice({ todosState: "none", todos: [] }), "empty");
  assert.equal(Lib.todosNotice({ todosState: "ok", todos: [todo(1, "pending")] }), "");
  assert.equal(Lib.todosNotice({ todos: [todo(1, "pending")] }), "");
  assert.equal(Lib.todosNotice(null), "empty");
});

test("progress ring only counts completed and keeps cancelled/unknown out of the fraction", () => {
  const progress = Lib.progressFor([todo(1, "completed"), todo(2, "cancelled"), todo(3, "weird"), todo(4, "pending")]);
  assert.equal(progress.completed, 1);
  assert.equal(progress.total, 2);
  assert.equal(Lib.ringFraction(progress), 0.5);
  assert.equal(Lib.ringFraction(Lib.progressFor([])), 0);
  assert.equal(Lib.ringFraction(Lib.progressFor([todo(1, "cancelled")])), 0);
  const dash = Lib.ringDash(0.25, 10);
  assert.ok(Math.abs(dash.circumference - 2 * Math.PI * 10) < 1e-9);
  assert.ok(Math.abs(dash.offset - dash.circumference * 0.75) < 1e-9);
  assert.equal(Lib.ringDash(5, 10).offset, 0);
  assert.equal(Lib.statusShape("waiting_user"), "waiting");
  assert.equal(Lib.statusShape("working"), "running");
  assert.equal(Lib.statusShape("future"), "unknown");
});

test("relative time buckets", () => {
  assert.deepEqual(Lib.relativeParts(NOW - 30 * 1000, NOW), { unit: "now", n: 0 });
  assert.deepEqual(Lib.relativeParts(NOW - 5 * 60 * 1000, NOW), { unit: "m", n: 5 });
  assert.deepEqual(Lib.relativeParts(NOW - 3 * 3600 * 1000, NOW), { unit: "h", n: 3 });
  assert.deepEqual(Lib.relativeParts(NOW - 2 * 86400 * 1000, NOW), { unit: "d", n: 2 });
  assert.deepEqual(Lib.relativeParts(NOW + 5000, NOW), { unit: "now", n: 0 });
  assert.equal(Lib.relativeParts(null, NOW), null);
});

test("snapshot diff reports new tasks and status transitions only", () => {
  const prev = Lib.normalizeSnapshot(board());
  const nextRaw = board();
  nextRaw.tasks[1].status = "failed";
  nextRaw.tasks.push({ id: 11, classId: 1, subAgentId: 4, task: "Fresh", status: "pending" });
  const changes = Lib.diffSnapshots(prev, Lib.normalizeSnapshot(nextRaw));
  assert.deepEqual(changes.map((c) => [c.kind, c.id, c.from, c.status]), [
    ["status", 2, "running", "failed"],
    ["new", 11, "", "pending"],
  ]);
  assert.deepEqual(Lib.diffSnapshots(null, prev), []);
  assert.deepEqual(Lib.diffSnapshots(prev, prev), []);
});

test("fuzzy matching prefers prefixes and word starts and rejects non-subsequences", () => {
  assert.equal(Lib.fuzzyScore("", "anything"), 0);
  assert.equal(Lib.fuzzyScore("zzz", "abc"), -1);
  assert.ok(Lib.fuzzyScore("fl", "Filter: failed") > 0);
  assert.ok(Lib.fuzzyScore("fail", "Failed tasks") > Lib.fuzzyScore("fail", "Show failed"));
  assert.ok(Lib.fuzzyScore("show fail", "Show failed") > 0);
  const items = [{ label: "Refresh" }, { label: "Show failed" }, { label: "Failed tasks" }, { label: "x", keywords: "failed" }];
  assert.deepEqual(Lib.rankItems(items, "fail", 10).map((i) => i.label), ["Failed tasks", "Show failed", "x"]);
  assert.deepEqual(Lib.rankItems(items, "", 2).map((i) => i.label), ["Refresh", "Show failed"]);
  assert.deepEqual(Lib.rankItems(items, "qqq", 5), []);
});

function overlaps(a, b) {
  return a.x < b.x + b.width && b.x < a.x + a.width && a.y < b.y + b.height && b.y < a.y + a.height;
}

function familyBoard() {
  const tasks = [];
  for (let n = 21; n <= 30; n += 1) {
    tasks.push({
      id: n, classId: 1, subAgentId: 4, task: `task ${n}`, status: "running",
      updatedAt: new Date(2026, 11, 20, 10, n, 0).toISOString(), todos: [],
    });
  }
  const center = tasks.find((task) => task.id === 25);
  center.todos = Array.from({ length: 15 }, (_, i) => todo(i + 1, i === 13 ? "in_progress" : i < 13 ? "completed" : "pending"));
  tasks.push({ id: 99, classId: 2, subAgentId: 5, task: "other worker", status: "failed", updatedAt: new Date(2026, 11, 20, 12, 0, 0).toISOString() });
  return {
    classes: [{ id: 1, name: "Research" }, { id: 2, name: "Writing" }],
    subAgents: [{ id: 4, classId: 1, name: "Reader" }, { id: 5, classId: 2, name: "Writer" }],
    tasks,
  };
}

test("local mind map is centred on the selected task, windowed and never the whole workspace", () => {
  const layout = Lib.layoutFocusMap(familyBoard(), 25);
  assert.equal(layout.centerKey, "task:25");
  const taskNodes = layout.nodes.filter((n) => n.type === "task");
  assert.equal(taskNodes.length, 7, "selected task plus at most six neighbours");
  assert.deepEqual(taskNodes.map((n) => n.id), [28, 27, 26, 25, 24, 23, 22]);
  assert.equal(taskNodes.filter((n) => n.isCenter).length, 1);
  assert.ok(!layout.nodes.some((n) => n.id === 99 && n.type === "task"), "other workers are excluded");
  assert.equal(layout.nodes.filter((n) => n.type === "class").length, 1);
  assert.equal(layout.nodes.filter((n) => n.type === "worker").length, 1);
  const todoNodes = layout.nodes.filter((n) => n.type === "todo");
  assert.equal(todoNodes.length, 11);
  assert.ok(todoNodes.some((n) => n.status === "in_progress"), "current step stays visible when the checklist is capped");
  const more = layout.nodes.find((n) => n.type === "more");
  assert.equal(more.count, 4);
  // 1 class->worker, 7 worker->task, 11+1 center->todo
  assert.equal(layout.edges.length, 1 + 7 + 12);
  for (let i = 0; i < layout.nodes.length; i += 1) {
    for (let j = i + 1; j < layout.nodes.length; j += 1) {
      assert.equal(overlaps(layout.nodes[i], layout.nodes[j]), false, `${layout.nodes[i].key} overlaps ${layout.nodes[j].key}`);
    }
  }
  for (const node of layout.nodes) {
    assert.ok(node.x >= 0 && node.y >= 0, `${node.key} inside canvas`);
    assert.ok(node.x + node.width <= layout.width && node.y + node.height <= layout.height, `${node.key} fits`);
  }
  const centre = layout.nodes.find((n) => n.key === "task:25");
  const todoCol = layout.nodes.filter((n) => n.type === "todo" || n.type === "more");
  const mid = (todoCol[0].centerY + todoCol[todoCol.length - 1].centerY) / 2;
  assert.ok(Math.abs(mid - centre.centerY) < 0.001, "checklist is centred on the selected task");
  const worker = layout.nodes.find((n) => n.type === "worker");
  assert.ok(Math.abs(worker.centerY - centre.centerY) < 0.001);
});

test("local mind map handles missing tasks, tiny families and checklist-free tasks", () => {
  assert.deepEqual(Lib.layoutFocusMap(familyBoard(), 12345), { nodes: [], edges: [], width: 0, height: 0, centerKey: "" });
  assert.deepEqual(Lib.layoutFocusMap(null, 1).nodes, []);
  const lonely = Lib.layoutFocusMap(familyBoard(), 99);
  assert.deepEqual(lonely.nodes.map((n) => n.type).sort(), ["class", "task", "worker"]);
  assert.equal(lonely.edges.length, 2);
  assert.ok(lonely.width > 0 && lonely.height > 0);
  const small = Lib.layoutFocusMap({
    classes: [{ id: 1, name: "A" }],
    subAgents: [{ id: 4, classId: 1, name: "B" }],
    tasks: [{ id: 1, classId: 1, subAgentId: 4, task: "t", status: "running", todos: [todo(1, "completed"), todo(2, "cancelled"), todo(3, "pending")] }],
  }, 1);
  const taskNode = small.nodes.find((n) => n.type === "task");
  assert.equal(taskNode.progressText, "1/2", "cancelled stays out of the denominator");
  assert.equal(small.nodes.filter((n) => n.type === "todo").length, 3);
});

test("map keyboard model pans, zooms about the centre, resets and ignores other keys", () => {
  const view = { zoom: 1, panX: 0, panY: 0 };
  const o = { width: 800, height: 600 };
  assert.deepEqual(Lib.applyMapKey(view, "ArrowLeft", o), { zoom: 1, panX: 48, panY: 0 });
  assert.deepEqual(Lib.applyMapKey(view, "ArrowRight", o), { zoom: 1, panX: -48, panY: 0 });
  assert.deepEqual(Lib.applyMapKey(view, "ArrowUp", o), { zoom: 1, panX: 0, panY: 48 });
  assert.deepEqual(Lib.applyMapKey(view, "ArrowDown", { ...o, shift: true }), { zoom: 1, panX: 0, panY: -144 });
  const zoomed = Lib.applyMapKey(view, "+", o);
  assert.ok(Math.abs(zoomed.zoom - 1.2) < 1e-9);
  // The point under the viewport centre stays put.
  assert.ok(Math.abs((400 - zoomed.panX) / zoomed.zoom - 400) < 1e-6);
  assert.ok(Math.abs((300 - zoomed.panY) / zoomed.zoom - 300) < 1e-6);
  assert.ok(Lib.applyMapKey(view, "-", o).zoom < 1);
  assert.deepEqual(Lib.applyMapKey(view, "0", o), { fit: true });
  assert.equal(Lib.applyMapKey(view, "x", o), null);
  const max = { zoom: Lib.MAP_ZOOM_MAX, panX: 3, panY: 4 };
  assert.deepEqual(Lib.applyMapKey(max, "+", o), max);
  assert.ok(Lib.zoomAbout({ zoom: 0.31, panX: 0, panY: 0 }, 0.1, 0, 0).zoom >= Lib.MAP_ZOOM_MIN);
});

test("map view clamping keeps part of the graph reachable and fit centres it", () => {
  const content = { width: 1000, height: 500 };
  const viewport = { width: 800, height: 600 };
  const far = Lib.clampView({ zoom: 1, panX: 5000, panY: -5000 }, content, viewport, 80);
  assert.equal(far.panX, 720);
  assert.equal(far.panY, 80 - 500);
  const left = Lib.clampView({ zoom: 1, panX: -5000, panY: 0 }, content, viewport, 80);
  assert.equal(left.panX, 80 - 1000);
  const fit = Lib.fitView(content, viewport, 24);
  assert.ok(Math.abs(fit.zoom - 0.752) < 1e-9);
  assert.ok(Math.abs(fit.panX - 24) < 1e-9);
  assert.ok(Math.abs(fit.panY - 112) < 1e-9);
  assert.deepEqual(Lib.fitView({ width: 0, height: 0 }, viewport), { zoom: 1, panX: 0, panY: 0 });
  assert.ok(Lib.fitView({ width: 10, height: 10 }, viewport).zoom <= 1.25);
});

test("existing contract exports are still present", () => {
  for (const name of [
    "parseAccessHash", "buildQuery", "hostCapabilityBase", "hostFocusPath", "statusBucket", "normalizeSnapshot", "createBoardCache",
    "filterSnapshot", "buildBoardColumns", "progressFor", "createSseParser", "createBoardRefresher",
    "createFocusCoordinator", "validatePreviewMessage", "parseTasksActivePayload", "createParentHandshake",
    "createNativeBridgeChannel", "layoutMindMap", "taskTitle", "currentTodo", "visibleTodos",
  ]) {
    assert.equal(typeof Lib[name], "function", name);
  }
});

test("static shell follows the host theme contract", () => {
  const html = read("./index.html");
  const head = html.slice(0, html.indexOf("<body"));
  assert.ok(head.indexOf('href="theme.css"') !== -1 && head.indexOf('href="theme.css"') < head.indexOf('href="style.css"'));
  assert.ok(head.includes('<script src="theme.js"></script>'));
  assert.ok(html.indexOf('src="lib.js"') < html.indexOf('src="app.js"'));
  assert.ok(!/https?:\/\//.test(html), "no remote resources");
  assert.ok(html.includes('aria-live="polite"'));
  const css = read("./style.css");
  assert.equal(/#[0-9a-fA-F]{3,8}\b/.test(css), false);
  assert.equal(css.includes("prefers-color-scheme"), false);
  assert.ok(css.includes("prefers-reduced-motion"));
  assert.ok(css.includes("0.5px solid var(--border"));
  assert.ok(css.includes("var(--focus-ring)"));
  assert.ok(css.includes("--tk-ease: 150ms ease"));
  assert.ok(css.includes("(pointer: coarse)"));
  assert.ok(!/@import|url\(/.test(css), "no remote fonts or images");
  const app = read("./app.js");
  assert.ok(app.includes("window.XgrassTheme"));
  assert.match(app, /Theme\.start\(/);
  assert.ok(app.includes("Theme.onChange"));
});

test("width-aware truncation counts wide glyphs wider than latin ones", () => {
  assert.equal(Lib.truncateToWidth("short", 100, 6, 12), "short");
  assert.equal(Lib.truncateToWidth("abcdefghij", 30, 6, 12), "abc\u2026");
  assert.equal(Lib.truncateToWidth("\u4e00\u4e8c\u4e09\u56db\u4e94", 40, 6, 12), "\u4e00\u4e8c\u2026");
  assert.equal(Lib.truncateToWidth("", 10, 6, 12), "");
  assert.equal(Lib.truncateToWidth(null, 10, 6, 12), "");
  assert.equal(Lib.truncateToWidth("abcdef", 1, 6, 12), "\u2026");
  const long = "\u8fd9\u662f\u4e00\u4e2a\u975e\u5e38\u957f\u7684\u4efb\u52a1\u6807\u9898".repeat(6);
  const cut = Lib.truncateToWidth(long, 160, 6.6, 12.5);
  assert.ok(Array.from(cut).length * 12.5 <= 160 + 12.5, "fits the node budget");
  assert.ok(cut.endsWith("\u2026"));
});
