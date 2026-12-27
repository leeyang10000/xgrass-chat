import test from "node:test";
import assert from "node:assert/strict";
import { createRequire } from "node:module";

const require = createRequire(import.meta.url);
const Activity = require("./activity.js");

function ev(callId, tool, phase, ts, detail, extra) {
  return Object.assign({ callId, source: "worker", server: "pty", tool, phase, ts, detail }, extra || {});
}

test("normalizeEvent keeps only whitelisted worker metadata and never terminal content", () => {
  const entry = Activity.normalizeEvent(
    ev("c1", "write", "succeeded", 10, {
      sessionId: "abc-1",
      submitted: false,
      text: "rm -rf /",
      data: "secret",
      lineBegin: 3,
      lineEnd: 9,
      totalLines: 20,
      code: "bad code!",
    }),
  );
  assert.deepEqual(entry.detail, {
    sessionId: "abc-1",
    submitted: false,
    lineBegin: 3,
    lineEnd: 9,
    totalLines: 20,
  });
  assert.equal("text" in entry.detail, false);
  assert.equal("data" in entry.detail, false);
});

test("normalizeEvent rejects non-worker sources, unknown phases and missing tools", () => {
  assert.equal(Activity.normalizeEvent(null), null);
  assert.equal(Activity.normalizeEvent(ev("c", "read", "succeeded", 1, {}, { source: "user" })), null);
  assert.equal(Activity.normalizeEvent(ev("c", "read", "weird", 1, {})), null);
  assert.equal(Activity.normalizeEvent(ev("c", "", "started", 1, {})), null);
  assert.equal(Activity.normalizeEvent({ phase: "started", tool: "read" }).callId, null);
});

test("sanitizeDetail drops invalid session ids and non-integer counters", () => {
  const out = Activity.sanitizeDetail({
    sessionId: "has space",
    lineBegin: -1,
    lineEnd: 1.5,
    totalLines: "9",
    truncated: "yes",
  });
  assert.deepEqual(out, {});
});

test("started and terminal events merge into one entry by callId", () => {
  const tl = Activity.createTimeline();
  const a = tl.ingest(ev("c1", "create", "started", 100, {}));
  assert.equal(a.isNew, true);
  assert.equal(tl.counts().active, 1);
  const b = tl.ingest(ev("c1", "create", "succeeded", 150, { sessionId: "s1" }));
  assert.equal(b.changed, true);
  assert.equal(b.isNew, false);
  const entries = tl.entries();
  assert.equal(entries.length, 1);
  assert.equal(entries[0].phase, "succeeded");
  assert.equal(entries[0].sessionId, "s1");
  assert.equal(entries[0].startedTs, 100);
  assert.equal(tl.counts().active, 0);
});

test("a late or replayed started event never downgrades a finished call", () => {
  const tl = Activity.createTimeline();
  tl.ingest(ev("c1", "read", "succeeded", 200, { sessionId: "s1", lineBegin: 0, lineEnd: 5, totalLines: 5, truncated: false }));
  const late = tl.ingest(ev("c1", "read", "started", 100, { sessionId: "s1" }));
  assert.equal(late.changed, false);
  assert.equal(tl.entries()[0].phase, "succeeded");
});

test("duplicate event ids are ignored so SSE replays do not double count", () => {
  const tl = Activity.createTimeline();
  const first = tl.ingest(ev("c1", "list", "started", 1, {}), "7:1");
  const again = tl.ingest(ev("c1", "list", "started", 1, {}), "7:1");
  assert.equal(first.changed, true);
  assert.equal(again.duplicate, true);
  assert.equal(again.changed, false);
  assert.equal(tl.entries().length, 1);
});

test("retention limit drops the oldest finished entries first and keeps running calls", () => {
  const tl = Activity.createTimeline({ limit: 3 });
  tl.ingest(ev("run", "read", "started", 1, { sessionId: "s1" }));
  for (let i = 0; i < 6; i += 1) {
    tl.ingest(ev("d" + i, "list", "succeeded", 10 + i, {}));
  }
  const keys = tl.entries().map((entry) => entry.key);
  assert.equal(keys.length, 3);
  assert.ok(keys.includes("run"), "the still-running call survives trimming");
  assert.deepEqual(keys.slice(1), ["d4", "d5"]);
});

test("limit option is clamped to a sane range", () => {
  assert.equal(Activity.createTimeline({ limit: 0 }).limit, Activity.DEFAULT_LIMIT);
  assert.equal(Activity.createTimeline({ limit: 99999 }).limit, Activity.MAX_LIMIT);
  assert.equal(Activity.createTimeline().limit, Activity.DEFAULT_LIMIT);
});

test("bySession and forSession group entries; sessionless calls land under the empty key", () => {
  const tl = Activity.createTimeline();
  tl.ingest(ev("a", "write", "succeeded", 1, { sessionId: "s1", submitted: true }));
  tl.ingest(ev("b", "read", "succeeded", 2, { sessionId: "s2", lineBegin: 0, lineEnd: 1, totalLines: 1, truncated: false }));
  tl.ingest(ev("c", "list", "succeeded", 3, {}));
  tl.ingest(ev("d", "close", "succeeded", 4, { sessionId: "s1" }));
  const groups = tl.bySession();
  assert.deepEqual(Object.keys(groups).sort(), ["", "s1", "s2"]);
  assert.equal(groups.s1.length, 2);
  assert.equal(tl.forSession("s2").length, 1);
  assert.equal(tl.forSession("nope").length, 0);
});

test("counts report running and failed calls", () => {
  const tl = Activity.createTimeline();
  tl.ingest(ev("a", "write", "started", 1, { sessionId: "s1" }));
  tl.ingest(ev("b", "read", "failed", 2, { sessionId: "s1", code: "TERMINAL_FORBIDDEN" }));
  tl.ingest(ev("c", "read", "cancelled", 3, {}));
  assert.deepEqual(tl.counts(), { total: 3, active: 1, failed: 1 });
  tl.clear();
  assert.deepEqual(tl.counts(), { total: 0, active: 0, failed: 0 });
});

test("describe: read shows 1-based line range from the 0-based lineBegin and the truncation flag", () => {
  const base = { tool: "read", phase: "succeeded", sessionId: "s1" };
  const plain = Activity.describe(
    Object.assign({ detail: { lineBegin: 9, lineEnd: 20, totalLines: 120, truncated: false } }, base),
    "zh",
  );
  assert.equal(plain.text, "已读取 · 第 10–20 行 / 共 120 行");
  assert.equal(plain.status, "ok");
  const cut = Activity.describe(
    Object.assign({ detail: { lineBegin: 9, lineEnd: 20, totalLines: 120, truncated: true } }, base),
    "zh",
  );
  assert.equal(cut.text, "已读取 · 第 10–20 行 / 共 120 行 · 已截断");
  const en = Activity.describe(
    Object.assign({ detail: { lineBegin: 0, lineEnd: 5, totalLines: 5, truncated: true } }, base),
    "en",
  );
  assert.equal(en.text, "Read output · Lines 1–5 of 5 · truncated");
});

test("describe: empty reads, missing ranges and unknown truncation are stated, not guessed", () => {
  const base = { tool: "read", phase: "succeeded" };
  assert.equal(
    Activity.describe(Object.assign({ detail: { lineBegin: 0, lineEnd: 0, totalLines: 0, truncated: false } }, base), "zh").detail,
    "无输出（共 0 行）",
  );
  assert.equal(Activity.describe(Object.assign({ detail: {} }, base), "zh").detail, "行范围未知");
  assert.equal(
    Activity.describe(Object.assign({ detail: { lineBegin: 0, lineEnd: 4, totalLines: 4 } }, base), "en").detail,
    "Lines 1–4 of 4 · truncation unknown",
  );
});

test("describe: write reports submitted, not submitted, or unknown", () => {
  const base = { tool: "write", phase: "succeeded" };
  assert.equal(Activity.describe(Object.assign({ detail: { submitted: true } }, base), "zh").detail, "已提交（按下 Enter）");
  assert.equal(Activity.describe(Object.assign({ detail: { submitted: false } }, base), "zh").detail, "未提交（仅输入）");
  assert.equal(Activity.describe(Object.assign({ detail: {} }, base), "zh").detail, "提交状态未知");
  assert.equal(Activity.describe(Object.assign({ detail: { submitted: false } }, base), "en").detail, "not submitted (typed only)");
});

test("describe: create, close, list, failure and cancellation copy in both locales", () => {
  const mk = (tool, phase, detail) => ({ tool, phase, detail: detail || {} });
  assert.equal(Activity.describe(mk("create", "started"), "zh").text, "正在创建 Agent 会话");
  assert.equal(Activity.describe(mk("create", "succeeded"), "en").text, "Created Agent session");
  assert.equal(Activity.describe(mk("close", "succeeded"), "zh").text, "已关闭 Agent 会话");
  assert.equal(Activity.describe(mk("list", "started"), "en").text, "Listing sessions");
  const failed = Activity.describe(mk("read", "failed", { code: "TERMINAL_FORBIDDEN" }), "zh");
  assert.equal(failed.text, "失败 · 读取 · TERMINAL_FORBIDDEN");
  assert.equal(failed.status, "failed");
  assert.equal(Activity.describe(mk("write", "failed"), "en").text, "Failed · write · unknown error");
  const cancelled = Activity.describe(mk("write", "cancelled"), "zh");
  assert.equal(cancelled.text, "已取消 · 写入");
  assert.equal(cancelled.status, "cancelled");
  assert.equal(Activity.describe(mk("mystery", "started"), "en").text, "Running mystery");
});

test("toolLabel names the tool in both locales and passes unknown tools through", () => {
  assert.equal(Activity.toolLabel("read", true), "读取");
  assert.equal(Activity.toolLabel("write", false), "write");
  assert.equal(Activity.toolLabel("mystery", true), "mystery");
});
