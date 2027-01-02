import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import {
  applyPreviewResponse,
  createPreviewLoader,
  hintToPayload,
  shouldDropWorkerLiveEvent,
} from "./taskPreview.ts";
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
