import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import {
  applyPreviewResponse,
  createPreviewLoader,
  draftPaneStatusAfterEvent,
  draftPaneTitle,
  hintToPayload,
  mergeStartedDraftPreview,
  normalizeTaskPreview,
  taskCardHint,
  shouldDropWorkerLiveEvent,
  taskDeliveryCount,
} from "./taskPreview.ts";
import { newAssistant } from "../turns.ts";
import type { TaskPreviewPayload as Payload } from "../types";

function payload(id: number, text: string, messages: Payload["messages"] = []): Payload {
  return {
    task: {
      id,
      classId: 1,
      subAgentId: 2,
      task: text,
      status: "running",
      createdAt: "t0",
      updatedAt: "t1",
    },
    subAgent: {
      id: 2,
      classId: 1,
      name: "worker",
      status: "working",
      createdAt: "t0",
      updatedAt: "t1",
    },
    class: {
      id: 1,
      name: "docs",
      description: "",
      systemPrompt: "",
      mcp: [],
      tools: [],
      skills: [],
      createdAt: "t0",
      updatedAt: "t1",
    },
    messages,
    summary: null,
  };
}

test("hintToPayload is absent without a card and fills known fields from one", () => {
  assert.equal(hintToPayload(5), null);
  const seeded = hintToPayload(5, {
    task: "inspect the tree",
    status: "running",
    subAgentId: 2,
    subAgentName: "reader",
    classId: 1,
    className: "docs",
  });
  assert.equal(seeded?.task.id, 5);
  assert.equal(seeded?.task.task, "inspect the tree");
  assert.equal(seeded?.subAgent.name, "reader");
  assert.equal(seeded?.class.name, "docs");
  assert.deepEqual(seeded?.messages, []);
});

test("a late meta response does not replace a full transcript", () => {
  const meta = payload(5, "from meta");
  const full = payload(5, "from full", [
    { role: "user", text: "hi", timestamp: 1 },
  ]);
  const afterMeta = applyPreviewResponse({ payload: null, full: false }, meta, false);
  assert.equal(afterMeta.full, false);
  assert.equal(afterMeta.payload?.task.task, "from meta");
  const afterFull = applyPreviewResponse(afterMeta, full, true);
  assert.equal(afterFull.full, true);
  assert.equal(afterFull.payload?.messages.length, 1);
  const lateMeta = applyPreviewResponse(afterFull, payload(5, "late meta"), false);
  assert.equal(lateMeta.payload?.task.task, "from full");
  assert.equal(lateMeta.payload?.messages.length, 1);
});

test("createPreviewLoader defaults to the outline transcript", async () => {
  const views: string[] = [];
  const load = createPreviewLoader(async (taskId, view) => {
    views.push(view);
    return payload(taskId, view);
  });
  await load(5);
  assert.deepEqual(views, ["outline"]);
});

test("createPreviewLoader shares one in-flight request per task and view", async () => {
  let fullCalls = 0;
  let metaCalls = 0;
  const load = createPreviewLoader(async (taskId, view) => {
    if (view === "meta") {
      metaCalls += 1;
      return payload(taskId, "meta");
    }
    fullCalls += 1;
    await Promise.resolve();
    return payload(taskId, "full", [{ role: "user", text: "hi", timestamp: 1 }]);
  });
  const [first, second] = await Promise.all([load(5, "full"), load(5, "full")]);
  assert.equal(fullCalls, 1);
  assert.equal(first.task.task, "full");
  assert.equal(second.messages.length, 1);
  const [metaFirst, metaSecond] = await Promise.all([
    load(5, "meta"),
    load(5, "meta"),
  ]);
  assert.equal(metaCalls, 1);
  assert.equal(metaFirst.task.task, "meta");
  assert.equal(metaSecond.task.task, "meta");
  await load(5, "full");
  assert.equal(fullCalls, 2);
});

test("a user stop drops leftover live overlay events but keeps settle events", () => {
  assert.equal(shouldDropWorkerLiveEvent(false, "text-delta"), false);
  assert.equal(shouldDropWorkerLiveEvent(true, "text-delta"), true);
  assert.equal(shouldDropWorkerLiveEvent(true, "reasoning-delta"), true);
  assert.equal(shouldDropWorkerLiveEvent(true, "tool-start"), true);
  assert.equal(shouldDropWorkerLiveEvent(true, "tool-end"), true);
  assert.equal(shouldDropWorkerLiveEvent(true, "turn-start"), true);
  assert.equal(shouldDropWorkerLiveEvent(true, "message"), true);
  assert.equal(shouldDropWorkerLiveEvent(true, "interrupted"), false);
  assert.equal(shouldDropWorkerLiveEvent(true, "context"), false);
  const previewSrc = readFileSync(
    new URL("../components/TaskPreview.tsx", import.meta.url),
    "utf8",
  );
  assert.match(previewSrc, /interruptSubagent\([^,]+,\s*\{\s*mode:\s*"stop"/);
  assert.match(previewSrc, /shouldDropWorkerLiveEvent/);
});

test("draft previews tolerate missing worker, class and transcript", () => {
  const whole = payload(5, "go");
  assert.equal(normalizeTaskPreview(whole), whole);
  const sparse = normalizeTaskPreview({
    task: { id: 6, classId: null, subAgentId: null, task: null, status: "draft", sessionId: null },
    subAgent: null,
    class: null,
    messages: null,
  } as unknown as Payload);
  assert.equal(sparse.task.task, "");
  assert.equal(sparse.subAgent.name, "");
  assert.deepEqual(sparse.class.skills, []);
  assert.deepEqual(sparse.messages, []);
  const hint = taskCardHint({
    taskId: 6, sessionId: null, subAgentId: 2, subAgentName: "task",
    classId: 1, className: "worker", task: "", title: "新任务", status: "draft",
  });
  assert.equal(hintToPayload(6, hint)?.task.status, "draft");
  assert.equal(hint.title, "新任务");
});

test("a draft pane starts on live events and adopts refreshed metadata", () => {
  assert.equal(draftPaneStatusAfterEvent("", "working"), "running");
  assert.equal(draftPaneStatusAfterEvent("turn-start"), "running");
  assert.equal(draftPaneStatusAfterEvent("mode", "working"), undefined);
  const base = payload(7, "");
  const draft = { ...base, task: { ...base.task, status: "draft", sessionId: null } };
  const fresh = {
    ...base,
    task: { ...base.task, task: "go", title: "Go", status: "running", sessionId: "s9", subAgentId: 8 },
    subAgent: { ...base.subAgent, id: 8 },
  };
  assert.equal(mergeStartedDraftPreview(draft, draft), draft);
  const merged = mergeStartedDraftPreview(draft, fresh);
  assert.equal(merged.task.status, "running");
  assert.equal(merged.task.sessionId, "s9");
  assert.equal(merged.subAgent.id, 8);
  const stopped = { ...draft, task: { ...draft.task, status: "interrupted" } };
  assert.equal(mergeStartedDraftPreview(stopped, fresh).task.status, "interrupted");
});

test("the draft header swaps the placeholder for the derived title", () => {
  const hint = { task: "", title: "新任务", status: "draft" };
  assert.deepEqual(draftPaneTitle("draft", { hint }), { task: "", title: "新任务" });
  assert.deepEqual(
    draftPaneTitle("draft", { task: { task: "", title: "New task", status: "draft" } }),
    { task: "", title: "New task" },
  );
  const optimistic = { task: "", status: "running" };
  assert.deepEqual(
    draftPaneTitle("running", { hint, card: hint, task: optimistic, sent: "写周报" }),
    { task: "写周报" },
  );
  const card = { task: "写周报\n附数据", title: "周报", status: "working" };
  assert.deepEqual(
    draftPaneTitle("running", { hint, card, task: optimistic, sent: "写周报" }),
    { task: "写周报\n附数据", title: "周报" },
  );
  assert.equal(draftPaneTitle("running", { hint, card: hint, task: card }).title, "周报");
  assert.deepEqual(draftPaneTitle("running", { hint }), { task: "", title: "新任务" });
});

test("the host catalog decides how many files a task delivered", () => {
  const declared = [{ ...newAssistant(1), presented: [{ path: "/w/a.md" }] }];
  assert.equal(taskDeliveryCount(null, []), 0);
  assert.equal(taskDeliveryCount({ ...payload(1, "go"), deliveryCount: 0 }, declared), 0);
  assert.equal(taskDeliveryCount({ ...payload(1, "go"), deliveryCount: 3 }, []), 3);
});

test("older hosts count each file declared in the transcript once", () => {
  const row = { role: "assistant" as const, text: "", thinking: "", timestamp: 1, tools: [], stopReason: "stop" };
  assert.equal(taskDeliveryCount(payload(1, "go", [row]), [newAssistant(1)]), 0);
  const stored = payload(1, "go", [
    { ...row, workerSummary: { summary: "one", files: [{ path: "/w/a.md" }] } },
    { ...row, workerSummary: { summary: "two" } },
  ]);
  assert.equal(taskDeliveryCount(stored, []), 1);
  assert.equal(
    taskDeliveryCount({ ...payload(1, "go"), summary: { files: [{ path: "/w/a.md" }] } }, []),
    1,
  );
  assert.equal(
    taskDeliveryCount(stored, [
      {
        ...newAssistant(1),
        presented: [{ path: "/w/a.md" }, { path: "/w/b.md" }],
        workerSummary: { summary: "live", files: [{ path: "/w/c.md" }] },
      },
    ]),
    3,
  );
});

test("opening delivered files keeps the current task open", () => {
  const appSrc = readFileSync(new URL("../App.tsx", import.meta.url), "utf8");
  assert.match(appSrc, /onOpenLibrary=\{handleOpenLibraryTask\}/);
});
