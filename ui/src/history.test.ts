import test from "node:test";
import assert from "node:assert/strict";
import {
  applyProcessTurns,
  historyToEntries,
  normalizePreviewTurn,
} from "./history.ts";
import { questionFromTool } from "./question.ts";
import { mergePresentedFiles } from "./present.ts";
import type {
  AssistantEntry,
  HistoryItem,
  HistoryPayload,
  ToolStep,
} from "./types";

function assistant(overrides: Partial<Extract<HistoryItem, { role: "assistant" }>>) {
  return {
    role: "assistant" as const,
    text: "",
    thinking: "",
    timestamp: 1,
    tools: [],
    stopReason: "stop",
    ...overrides,
  };
}

function payload(messages: HistoryItem[]): HistoryPayload {
  return { messages, schedules: [] };
}

/** The `ask_user_question` step of the first process block on a turn. */
function askStep(entry: AssistantEntry): ToolStep {
  const block = entry.blocks.find((item) => item.kind === "process");
  assert.ok(block && block.kind === "process");
  const step = block.steps.find(
    (item): item is ToolStep =>
      item.kind === "tool" && item.name === "ask_user_question",
  );
  assert.ok(step);
  return step;
}

test("history keeps aborted and interrupted stop reasons across merge", () => {
  const aborted = historyToEntries(
    payload([
      assistant({ text: "partial", stopReason: "aborted" }),
      assistant({ text: "later" }),
    ]),
  ).entries[0];
  assert.equal(aborted.kind, "assistant");
  if (aborted.kind === "assistant") {
    assert.equal(aborted.stopReason, "aborted");
  }

  const interrupted = historyToEntries(
    payload([assistant({ text: "mid", stopReason: "interrupted" })]),
  ).entries[0];
  assert.equal(interrupted.kind, "assistant");
  if (interrupted.kind === "assistant") {
    assert.equal(interrupted.stopReason, "interrupted");
  }
});

test("consecutive stored messages keep their process and reply order", () => {
  const { entries } = historyToEntries(
    payload([
      assistant({
        thinking: "先看",
        tools: [
          {
            id: "read-1",
            name: "read",
            args: { path: "a" },
            content: "done",
          },
        ],
        text: "第一段",
      }),
      assistant({
        thinking: "再看",
        tools: [
          {
            id: "read-2",
            name: "read",
            args: { path: "b" },
            content: "done",
          },
        ],
        text: "第二段",
        usage: {
          inputTokens: 10,
          outputTokens: 5,
          totalTokens: 15,
        },
      }),
    ]),
  );

  assert.equal(entries.length, 1);
  const entry = entries[0];
  assert.equal(entry.kind, "assistant");
  if (entry.kind !== "assistant") return;
  assert.deepEqual(
    entry.blocks.map((block) => block.kind),
    ["process", "text", "process", "text"],
  );
  assert.deepEqual(
    entry.blocks.map((block) =>
      block.kind === "text" ? block.text : block.steps.length,
    ),
    [2, "第一段", 2, "第二段"],
  );
  assert.equal(entry.metrics?.inputTokens, 10);
  assert.equal(entry.metrics?.outputTokens, 5);
  assert.equal(entry.metrics?.totalTokens, 15);
});

test("a reloaded turn restores provider, duration and decode timing", () => {
  const { entries } = historyToEntries(
    payload([
      assistant({
        text: "好",
        usage: {
          inputTokens: 670,
          outputTokens: 164,
          cacheReadTokens: 8320,
          totalTokens: 9154,
          provider: "opencode-go",
          model: "deepseek-v4.1-flash",
          firstTokenMs: 1650,
          decodeMs: 2360,
          durationMs: 4010,
        },
      }),
    ]),
  );

  const entry = entries[0];
  assert.equal(entry.kind, "assistant");
  if (entry.kind !== "assistant") return;
  assert.equal(entry.durationMs, 4010);
  assert.equal(entry.metrics?.provider, "opencode-go");
  assert.equal(entry.metrics?.model, "deepseek-v4.1-flash");
  assert.equal(entry.metrics?.firstTokenMs, 1650);
  assert.equal(entry.metrics?.decodeMs, 2360);
  assert.equal(entry.metrics?.cacheReadTokens, 8320);
});

test("a folded multi-step round uses the round wall clock", () => {
  const { entries } = historyToEntries(
    payload([
      { role: "user", text: "查一下", timestamp: 1_000 },
      assistant({
        text: "先搜索",
        timestamp: 11_000,
        usage: {
          inputTokens: 10,
          outputTokens: 5,
          durationMs: 5_000,
        },
      }),
      assistant({
        text: "汇总",
        timestamp: 61_000,
        usage: {
          inputTokens: 20,
          outputTokens: 8,
          durationMs: 5_000,
        },
      }),
    ]),
  );

  assert.equal(entries.length, 2);
  const entry = entries[1];
  assert.equal(entry.kind, "assistant");
  if (entry.kind !== "assistant") return;
  assert.equal(entry.startedAt, 1_000);
  // 60 s from the prompt to the last activity, not the last call's 5 s.
  assert.equal(entry.durationMs, 60_000);
});

test("a single assistant after a user prompt uses the round wall clock", () => {
  const { entries } = historyToEntries(
    payload([
      { role: "user", text: "查一下", timestamp: 1_000 },
      assistant({
        text: "好",
        timestamp: 21_000,
        usage: { durationMs: 4_010 },
      }),
    ]),
  );

  const entry = entries[1];
  assert.equal(entry.kind, "assistant");
  if (entry.kind !== "assistant") return;
  assert.equal(entry.startedAt, 1_000);
  assert.equal(entry.durationMs, 20_000);
});

test("a message with only a reply stays a single text block", () => {
  const { entries } = historyToEntries(payload([assistant({ text: "只有正文" })]));
  const entry = entries[0];
  assert.equal(entry.kind, "assistant");
  if (entry.kind !== "assistant") return;
  assert.deepEqual(entry.blocks.map((block) => block.kind), ["text"]);
});

test("outline presented files paint without loading tool bodies", () => {
  const { entries } = historyToEntries(
    payload([
      assistant({
        seq: 2,
        text: "done",
        process: { tools: 1, pending: true },
        presented: [{ path: "/tmp/game.html", description: "贪吃蛇" }],
      }),
    ]),
  );
  const entry = entries[0];
  assert.equal(entry.kind, "assistant");
  if (entry.kind !== "assistant") return;
  assert.equal(entry.processPending, true);
  assert.deepEqual(entry.presented, [
    { path: "/tmp/game.html", description: "贪吃蛇" },
  ]);
});

test("outline citations reach the reply without loading tool bodies", () => {
  const { entries } = historyToEntries(
    payload([
      assistant({ seq: 2, text: "", process: { tools: 1, pending: true } }),
      assistant({
        seq: 4,
        text: "- Sunny. [1]",
        citations: [{ index: 1, kind: "web", title: "A", url: "https://a.test/" }],
      }),
    ]),
  );
  const entry = entries[0];
  assert.equal(entry.kind, "assistant");
  if (entry.kind !== "assistant") return;
  assert.equal(entry.citations.length, 1);
  assert.equal(entry.citations[0].index, 1);
});

test("a failed attempt outline row loads its thinking by attempt seq", () => {
  const { entries } = historyToEntries(
    payload([
      assistant({
        seq: 7,
        text: "",
        stopReason: "error",
        error: "reasoning budget exceeded",
        process: { thoughts: 1, pending: true },
      }),
    ]),
  );
  const entry = entries[0];
  assert.equal(entry.kind, "assistant");
  if (entry.kind !== "assistant") return;
  assert.equal(entry.processPending, true);
  assert.deepEqual(entry.processSeqs, [7]);
  assert.equal(entry.stopReason, "error");
  assert.equal(entry.error, "reasoning budget exceeded");
  const filled = applyProcessTurns(entry, [
    { seq: 7, thinking: "long private thinking", tools: [] },
  ]);
  assert.equal(filled.processPending, false);
  const process = filled.blocks.find((block) => block.kind === "process");
  assert.ok(process && process.kind === "process");
  const thinking = process.steps.find((step) => step.kind === "thinking");
  assert.equal(thinking?.kind, "thinking");
  if (thinking?.kind === "thinking") {
    assert.equal(thinking.text, "long private thinking");
  }
});

test("outline process buckets keep counts until tools load", () => {
  const { entries } = historyToEntries(
    payload([
      assistant({
        seq: 2,
        text: "done",
        process: { commands: 1, thoughts: 1, pending: true },
      }),
    ]),
  );
  const entry = entries[0];
  assert.equal(entry.kind, "assistant");
  if (entry.kind !== "assistant") return;
  assert.deepEqual(entry.processCounts, { commands: 1, thoughts: 1 });
  assert.equal(entry.processPending, true);
  assert.deepEqual(entry.processSeqs, [2]);
  assert.deepEqual(entry.blocks.map((block) => block.kind), ["text"]);

  const filled = applyProcessTurns(entry, [
    {
      seq: 2,
      thinking: "plan",
      tools: [{ id: "t1", name: "bash", args: {}, content: "SECRET OUTPUT" }],
    },
  ]);
  assert.equal(filled.processPending, false);
  assert.equal(filled.processSeqs, undefined);
  assert.deepEqual(
    filled.blocks.map((block) => block.kind),
    ["process", "text"],
  );
  const steps = filled.blocks[0];
  assert.equal(steps.kind, "process");
  if (steps.kind !== "process") return;
  assert.equal(steps.steps[0]?.kind, "thinking");
  assert.equal(steps.steps[1]?.kind, "tool");
  if (steps.steps[1]?.kind !== "tool") return;
  assert.equal(steps.steps[1].name, "bash");
  assert.equal(steps.steps[1].content, "SECRET OUTPUT");
});

test("a live overlay keeps historical process rows when later tools stream in", () => {
  const { entries } = historyToEntries(
    payload([
      assistant({
        seq: 2,
        text: "",
        process: { commands: 1, thoughts: 1, pending: true },
      }),
    ]),
  );
  const entry = entries[0];
  assert.equal(entry.kind, "assistant");
  if (entry.kind !== "assistant") return;
  const live: typeof entry = {
    ...entry,
    live: true,
    finalized: false,
    blocks: [
      {
        kind: "process",
        id: "live-process",
        steps: [
          {
            kind: "tool",
            id: "t2",
            name: "web_fetch",
            args: { url: "https://example/later" },
            content: "",
            isError: false,
            running: true,
            details: null,
          },
        ],
      },
    ],
  };
  const filled = applyProcessTurns(live, [
    {
      seq: 2,
      thinking: "plan",
      tools: [{ id: "t1", name: "web_fetch", args: { url: "https://example/first" }, content: "ok" }],
    },
  ]);
  assert.equal(filled.processPending, false);
  const process = filled.blocks.find((block) => block.kind === "process");
  assert.ok(process && process.kind === "process");
  assert.equal(process.steps[0]?.kind, "thinking");
  assert.equal(process.steps[1]?.kind, "tool");
  assert.equal(process.steps[2]?.kind, "tool");
  if (process.steps[1]?.kind !== "tool" || process.steps[2]?.kind !== "tool") return;
  assert.equal(process.steps[1].id, "t1");
  assert.equal(process.steps[2].id, "t2");
  assert.equal(process.steps[2].running, true);
});

test("a live overlay keeps running tool state when the same call is reloaded", () => {
  const { entries } = historyToEntries(
    payload([
      assistant({
        seq: 2,
        text: "",
        process: { commands: 1, pending: true },
      }),
    ]),
  );
  const entry = entries[0];
  assert.equal(entry.kind, "assistant");
  if (entry.kind !== "assistant") return;
  const live: typeof entry = {
    ...entry,
    live: true,
    finalized: false,
    blocks: [
      {
        kind: "process",
        id: "live-process",
        steps: [
          {
            kind: "tool",
            id: "t1",
            name: "web_fetch",
            args: { url: "https://example/first" },
            content: "",
            isError: false,
            running: true,
            details: null,
          },
        ],
      },
    ],
  };
  const filled = applyProcessTurns(live, [
    {
      seq: 2,
      thinking: "",
      tools: [{ id: "t1", name: "web_fetch", args: { url: "https://example/first" }, content: "" }],
    },
  ]);
  const process = filled.blocks.find((block) => block.kind === "process");
  assert.ok(process && process.kind === "process");
  assert.equal(process.steps[0]?.kind, "tool");
  if (process.steps[0]?.kind !== "tool") return;
  assert.equal(process.steps[0].running, true);
  assert.equal(process.steps.length, 1);
});

test("an empty turn reload still clears the pending process row", () => {
  const { entries } = historyToEntries(
    payload([
      assistant({
        seq: 2,
        text: "done",
        process: { commands: 1, pending: true },
      }),
    ]),
  );
  const entry = entries[0];
  assert.equal(entry.kind, "assistant");
  if (entry.kind !== "assistant") return;
  const filled = applyProcessTurns(entry, []);
  assert.equal(filled.processPending, false);
  assert.equal(filled.processSeqs, undefined);
});

test("normalizePreviewTurn reads turn bodies or extracts a full preview row", () => {
  assert.deepEqual(
    normalizePreviewTurn(
      { seq: 2, thinking: "plan", tools: [{ id: "t1", name: "bash", args: {} }] },
      2,
    ),
    { seq: 2, thinking: "plan", tools: [{ id: "t1", name: "bash", args: {} }] },
  );
  const extracted = normalizePreviewTurn(
    {
      messages: [
        { role: "user", text: "go", timestamp: 1 },
        {
          role: "assistant",
          seq: 2,
          text: "done",
          thinking: "plan",
          tools: [{ id: "t1", name: "bash", args: {}, content: "out" }],
        },
      ],
    },
    2,
  );
  assert.equal(extracted.thinking, "plan");
  assert.equal(extracted.tools?.[0]?.content, "out");
});

test("merged outline rows sum process buckets and seqs", () => {
  const { entries } = historyToEntries(
    payload([
      assistant({
        seq: 2,
        text: "one",
        process: { commands: 2, pending: true },
      }),
      assistant({
        seq: 5,
        text: "two",
        process: { reads: 3, pending: true },
      }),
    ]),
  );
  const entry = entries[0];
  assert.equal(entry.kind, "assistant");
  if (entry.kind !== "assistant") return;
  assert.deepEqual(entry.processCounts, { commands: 2, reads: 3 });
  assert.deepEqual(entry.processSeqs, [2, 5]);
  assert.equal(entry.processPending, true);
});

test("a reloaded image attachment keeps its path for preview", () => {
  const { entries } = historyToEntries(
    payload([
      {
        role: "user",
        text: "看看这张图",
        timestamp: 2,
        attachments: [
          { name: "images.jpg", path: "C:\\data\\uploads\\abc-images.jpg" },
        ],
      },
    ]),
  );

  const entry = entries[0];
  assert.equal(entry.kind, "user");
  if (entry.kind !== "user") return;
  assert.deepEqual(entry.attachments, [
    { name: "images.jpg", path: "C:\\data\\uploads\\abc-images.jpg" },
  ]);
  assert.equal(entry.attachments?.[0].previewUrl, undefined);
});

test("a stored reminder restores its schedule card instead of a user bubble", () => {
  const schedule = {
    id: "s1",
    title: "喝水",
    prompt: "多喝水",
    rrule: "",
    target: "this_session",
    frequency: "每天",
    timeZone: "UTC",
    createdAt: 1,
    updatedAt: 1,
    nextAt: null,
    lastFiredAt: null,
    lastOccurrenceAt: null,
  };
  const { entries } = historyToEntries({
    messages: [
      {
        role: "user",
        text: "[SCHEDULE REMINDER]",
        timestamp: 100,
        reminder: {
          scheduleId: "s1",
          title: "喝水",
          prompt: "多喝水",
          occurrenceAt: 99,
        },
      },
    ],
    schedules: [schedule],
  });
  const entry = entries[0];
  assert.equal(entry.kind, "reminder");
  if (entry.kind !== "reminder") return;
  assert.equal(entry.schedule.id, "s1");
  assert.equal(entry.schedule.title, "喝水");
  assert.equal(entry.occurrenceAt, 99);
});

test("a legacy reminder without an id matches its schedule by title", () => {
  const schedule = {
    id: "s1",
    title: "喝水",
    prompt: "多喝水",
    rrule: "",
    target: "this_session",
    frequency: "每天",
    timeZone: "UTC",
    createdAt: 1,
    updatedAt: 1,
    nextAt: null,
    lastFiredAt: null,
    lastOccurrenceAt: null,
  };
  const { entries } = historyToEntries({
    messages: [
      {
        role: "user",
        text: "[SCHEDULE REMINDER]",
        timestamp: 100,
        reminder: { title: "喝水", prompt: "多喝水" },
      },
    ],
    schedules: [schedule],
  });
  const entry = entries[0];
  assert.equal(entry.kind, "reminder");
  if (entry.kind !== "reminder") return;
  assert.equal(entry.schedule.id, "s1");
  assert.equal(entry.occurrenceAt, 100);
});

test("a schedule card is rebuilt from the tool content when meta is absent", () => {
  const record = {
    id: "s1",
    title: "喝水",
    prompt: "多喝水",
    rrule: "",
    target: "this_session",
    frequency: "每天",
    timeZone: "UTC",
    createdAt: 1,
    updatedAt: 1,
    nextAt: null,
    lastFiredAt: null,
    lastOccurrenceAt: null,
  };
  const { entries } = historyToEntries(
    payload([
      assistant({
        tools: [
          {
            id: "c1",
            name: "schedule_create",
            args: {},
            content: JSON.stringify(record),
          },
        ],
      }),
    ]),
  );
  const entry = entries[0];
  assert.equal(entry.kind, "assistant");
  if (entry.kind !== "assistant") return;
  assert.equal(entry.cards[0]?.id, "s1");
});

test("a merged todo call restores the full checklist from details", () => {
  const { entries } = historyToEntries(
    payload([
      assistant({
        tools: [
          {
            id: "c1",
            name: "todo_write",
            args: {
              merge: true,
              todos: [{ id: "b", content: "two", status: "completed" }],
            },
            content: "ok",
            details: {
              todos: [
                { id: "a", content: "one", status: "completed" },
                { id: "b", content: "two", status: "completed" },
              ],
            },
          },
        ],
      }),
    ]),
  );
  const entry = entries[0];
  assert.equal(entry.kind, "assistant");
  if (entry.kind !== "assistant") return;
  const block = entry.blocks[0];
  assert.equal(block.kind, "process");
  if (block.kind !== "process") return;
  const step = block.steps[0];
  assert.equal(step.kind, "tool");
  if (step.kind !== "tool") return;
  assert.deepEqual(
    step.todos?.map((todo) => todo.id),
    ["a", "b"],
  );
});

test("a settled subagent restores its delegation card", () => {
  const { entries } = historyToEntries(
    payload([
      assistant({
        tools: [
          {
            id: "c1",
            name: "subagent",
            args: { name: "agent-1" },
            content: "started subagent agent-1",
            details: {
              subagent: {
                name: "agent-1",
                status: "inactive",
                text: "done",
                tools: [{ name: "read", done: true }],
                reason: "completed",
              },
            },
          },
        ],
      }),
    ]),
  );
  const entry = entries[0];
  assert.equal(entry.kind, "assistant");
  if (entry.kind !== "assistant") return;
  const block = entry.blocks[0];
  assert.equal(block.kind, "process");
  if (block.kind !== "process") return;
  const step = block.steps[0];
  assert.equal(step.kind, "tool");
  if (step.kind !== "tool") return;
  assert.equal(step.subagent?.name, "agent-1");
  assert.equal(step.subagent?.status, "inactive");
  assert.equal(step.subagent?.text, "done");
  assert.equal(step.subagent?.tools[0]?.name, "read");
});

test("a child JSONL fixture renders user, tool and assistant rows", () => {
  const { entries } = historyToEntries(
    payload([
      { role: "user", text: "inspect the repo", timestamp: 1 },
      assistant({
        thinking: "check files",
        tools: [
          {
            id: "read-1",
            name: "read",
            args: { path: "README.md" },
            content: "contents",
          },
        ],
        text: "The repo is fine.",
        timestamp: 2,
      }),
    ]),
  );
  assert.equal(entries.length, 2);
  assert.equal(entries[0]?.kind, "user");
  const reply = entries[1];
  assert.equal(reply?.kind, "assistant");
  if (reply?.kind !== "assistant") return;
  assert.deepEqual(
    reply.blocks.map((block) => block.kind),
    ["process", "text"],
  );
  const process = reply.blocks[0];
  assert.equal(process?.kind, "process");
  if (process?.kind !== "process") return;
  assert.equal(process.steps[0]?.kind, "thinking");
  assert.equal(process.steps[1]?.kind, "tool");
  assert.equal(reply.blocks[1]?.kind, "text");
});

test("dispatch_task replay builds a task card", () => {
  const { entries } = historyToEntries(
    payload([
      assistant({
        tools: [
          {
            id: "c1",
            name: "dispatch_task",
            args: { sub_agent_id: 3, task: "audit the repo" },
            content: "queued",
            details: {
              taskCard: {
                taskId: 11,
                sessionId: "child-1",
                subAgentId: 3,
                subAgentName: "agent-1",
                classId: 2,
                className: "worker",
                task: "audit the repo",
                status: "running",
              },
            },
          },
        ],
      }),
    ]),
  );
  const entry = entries[0];
  assert.equal(entry.kind, "assistant");
  if (entry.kind !== "assistant") return;
  assert.equal(entry.taskCards.length, 1);
  assert.equal(entry.taskCards[0]?.taskId, 11);
  assert.equal(entry.taskCards[0]?.subAgentName, "agent-1");
  assert.equal(entry.taskCards[0]?.task, "audit the repo");
  assert.equal(entry.taskCards[0]?.status, "running");
});

test("dispatch_task replay keeps the short card title", () => {
  const { entries } = historyToEntries(
    payload([
      assistant({
        tools: [
          {
            id: "c1",
            name: "dispatch_task",
            args: { sub_agent_id: 3, title: "审计仓库", task: "audit the repo" },
            content: "queued",
            details: {
              taskCard: {
                taskId: 11,
                sessionId: "child-1",
                subAgentId: 3,
                subAgentName: "agent-1",
                classId: 2,
                className: "worker",
                task: "audit the repo",
                title: "审计仓库",
                status: "running",
              },
            },
          },
        ],
      }),
    ]),
  );
  const entry = entries[0];
  assert.equal(entry.kind, "assistant");
  if (entry.kind !== "assistant") return;
  assert.equal(entry.taskCards[0]?.title, "审计仓库");
});

test("a batched dispatch replays every task card", () => {
  const { entries } = historyToEntries(
    payload([
      assistant({
        tools: [
          {
            id: "c1",
            name: "dispatch_task",
            args: { tasks: [] },
            content: "queued",
            details: {
              taskCards: [
                {
                  taskId: 11,
                  subAgentId: 3,
                  subAgentName: "agent-1",
                  classId: 2,
                  className: "worker",
                  task: "audit the repo",
                  status: "running",
                },
                {
                  taskId: 12,
                  subAgentId: 4,
                  subAgentName: "agent-2",
                  classId: 2,
                  className: "worker",
                  task: "write the weekly report",
                  status: "running",
                },
              ],
            },
          },
        ],
      }),
    ]),
  );
  const entry = entries[0];
  assert.equal(entry.kind, "assistant");
  if (entry.kind !== "assistant") return;
  assert.deepEqual(
    entry.taskCards.map((card) => card.taskId),
    [11, 12],
  );
});

test("a dispatch card keeps createdAt from the persisted task card", () => {
  const { entries } = historyToEntries(
    payload([
      assistant({
        tools: [
          {
            id: "c1",
            name: "dispatch_task",
            args: { task: "audit" },
            content: "queued",
            details: {
              taskCard: {
                taskId: 11,
                subAgentId: 3,
                subAgentName: "agent-1",
                classId: 2,
                className: "worker",
                task: "audit",
                status: "running",
                createdAt: "2026-12-29T01:02:03.000Z",
              },
            },
          },
        ],
      }),
    ]),
  );
  const entry = entries[0];
  assert.equal(entry.kind, "assistant");
  if (entry.kind !== "assistant") return;
  assert.equal(entry.taskCards[0]?.createdAt, "2026-12-29T01:02:03.000Z");
});

test("a persisted worker report folds into the following lead reply", () => {
  const summary = "## 凡人修仙传·续章\n\n灵界，外海之滨。";
  const report = {
    taskId: 7,
    sessionId: "s1",
    subAgentId: 3,
    subAgentName: "agent-1",
    classId: 2,
    className: "worker",
    task: "续写《凡人修仙传》",
    title: "凡人修仙传·续章",
    summary,
    status: "completed",
  };
  const { entries } = historyToEntries(
    payload([
      assistant({ text: "现在是 2026年12月13日（星期日）凌晨 2:09 …" }),
      assistant({
        text: summary,
        taskReport: report,
        tools: [
          {
            id: "p1",
            name: "present",
            args: { files: [{ path: "/tmp/续章.md" }] },
            content: "Presented /tmp/续章.md",
            details: {
              files: [{ path: "/tmp/续章.md", description: "续章" }],
            },
          },
        ],
      }),
      assistant({ text: "续章已经写好了。" }),
    ]),
  );

  assert.equal(entries.length, 2);
  const time = entries[0];
  assert.equal(time.kind, "assistant");
  if (time.kind !== "assistant") return;
  assert.equal(time.taskReports.length, 0);

  const reply = entries[1];
  assert.equal(reply.kind, "assistant");
  if (reply.kind !== "assistant") return;
  assert.deepEqual(reply.taskReports, [report]);
  assert.equal(reply.taskReports[0]?.summary, summary);
  assert.deepEqual(reply.presented, [
    { path: "/tmp/续章.md", description: "续章", taskId: 7 },
  ]);
  assert.deepEqual(
    reply.blocks.map((block) => (block.kind === "text" ? block.text : block.kind)),
    ["续章已经写好了。"],
  );
});

test("a trailing worker report folds into the dispatch turn that owns the task", () => {
  const report = {
    taskId: 7,
    subAgentId: 3,
    subAgentName: "agent-1",
    task: "查北京明天天气",
    summary: "晴",
    status: "completed",
  };
  const { entries } = historyToEntries(
    payload([
      assistant({
        text: "北京明天晴，注意保暖。",
        tools: [
          {
            id: "d1",
            name: "dispatch_task",
            args: { task: "查北京明天天气" },
            content: "queued",
            details: {
              taskCard: {
                taskId: 7,
                subAgentId: 3,
                subAgentName: "weather",
                classId: 1,
                className: "weather",
                task: "查北京明天天气",
                status: "completed",
              },
            },
          },
        ],
      }),
      assistant({ text: "晴", taskReport: report }),
    ]),
  );
  assert.equal(entries.length, 1);
  const row = entries[0];
  assert.equal(row.kind, "assistant");
  if (row.kind !== "assistant") return;
  assert.equal(row.taskCards[0]?.taskId, 7);
  assert.equal(row.taskReports[0]?.taskId, 7);
  assert.equal(row.taskReports[0]?.summary, "晴");
  assert.deepEqual(
    row.blocks.filter((block) => block.kind === "text").map((block) => block.text),
    ["北京明天晴，注意保暖。"],
  );
});

test("a worker report row restores aggregated child usage and duration", () => {
  const report = {
    taskId: 7,
    subAgentId: 3,
    subAgentName: "agent-1",
    task: "写夜班安排",
    status: "completed",
    summary: "完成",
  };
  const { entries } = historyToEntries(
    payload([
      assistant({
        text: "完成",
        taskReport: report,
        usage: {
          inputTokens: 12,
          outputTokens: 4,
          totalTokens: 16,
          durationMs: 3_200,
        },
      }),
    ]),
  );
  assert.equal(entries.length, 1);
  const entry = entries[0];
  assert.equal(entry.kind, "assistant");
  if (entry.kind !== "assistant") return;
  assert.equal(entry.durationMs, 3_200);
  assert.equal(entry.metrics?.inputTokens, 12);
  assert.equal(entry.metrics?.outputTokens, 4);
  assert.equal(entry.metrics?.totalTokens, 16);
});

test("a persisted worker report restores its citation catalog", () => {
  const report = {
    taskId: 8,
    subAgentId: 3,
    subAgentName: "agent-1",
    task: "调研",
    title: "来源",
    summary: "结论 [1]。",
    status: "completed",
    citations: [
      { index: 1, kind: "web", title: "A", url: "https://a.test" },
      { index: 2, kind: "kb", filename: "manual.pdf", docId: "kb-1", pageNo: 2 },
    ],
  };
  const { entries } = historyToEntries(
    payload([assistant({ taskReport: report })]),
  );
  const entry = entries[0];
  assert.equal(entry.kind, "assistant");
  if (entry.kind !== "assistant") return;
  assert.deepEqual(
    entry.taskReports[0]?.citations?.map((citation) => citation.index),
    [1, 2],
  );
  assert.equal(entry.taskReports[0]?.citations?.[0]?.url, "https://a.test");
});

test("a persisted worker report restores the summary and file card", () => {
  const { entries } = historyToEntries(
    payload([
      assistant({
        text: "## 夜班结果\n\n全部完成。",
        tools: [
          {
            id: "p1",
            name: "present",
            args: { files: [{ path: "/tmp/夜班.md" }] },
            content: "Presented /tmp/夜班.md",
            details: {
              files: [{ path: "/tmp/夜班.md", description: "夜班安排" }],
            },
          },
        ],
      }),
    ]),
  );
  const entry = entries[0];
  assert.equal(entry.kind, "assistant");
  if (entry.kind !== "assistant") return;
  assert.equal(entry.blocks.some((block) => block.kind === "text" && block.text.includes("夜班结果")), true);
  assert.deepEqual(entry.presented, [
    { path: "/tmp/夜班.md", description: "夜班安排" },
  ]);
});

test("a present tool restores its path and description in the turn", () => {
  const { entries } = historyToEntries(
    payload([
      assistant({
        tools: [
          {
            id: "p1",
            name: "present",
            args: { files: [{ path: "C:/out/report.md" }] },
            content: "Presented C:/out/report.md",
            details: {
              files: [
                { path: "C:/out/report.md", description: "Final report" },
                { path: "C:/out/deck.pptx", description: "Slide deck" },
              ],
            },
          },
        ],
      }),
    ]),
  );
  const entry = entries[0];
  assert.equal(entry.kind, "assistant");
  if (entry.kind !== "assistant") return;
  assert.deepEqual(entry.presented, [
    { path: "C:/out/report.md", description: "Final report" },
    { path: "C:/out/deck.pptx", description: "Slide deck" },
  ]);
});

test("web_search details restore numbered citations on the turn", () => {
  const { entries } = historyToEntries(
    payload([
      assistant({
        tools: [
          {
            id: "w1",
            name: "web_search",
            args: { query: "rust" },
            details: {
              citations: [
                {
                  index: 1,
                  kind: "web",
                  title: "Rust",
                  url: "https://www.rust-lang.org/",
                  snippet: "A language.",
                  host: "rust-lang.org",
                },
                {
                  index: 2,
                  kind: "web",
                  title: "Book",
                  url: "https://doc.rust-lang.org/book/",
                  host: "doc.rust-lang.org",
                },
              ],
            },
          },
          {
            id: "w2",
            name: "web_fetch",
            args: { url: "https://www.rust-lang.org/" },
            details: {
              citations: [
                {
                  index: 1,
                  kind: "web",
                  title: "Rust",
                  url: "https://www.rust-lang.org/",
                  host: "rust-lang.org",
                },
              ],
            },
          },
        ],
        text: "Rust is fast [claim](cite:1).",
      }),
    ]),
  );
  const entry = entries[0];
  assert.equal(entry.kind, "assistant");
  if (entry.kind !== "assistant") return;
  assert.equal(entry.citations.length, 2);
  assert.equal(entry.citations[0].url, "https://www.rust-lang.org/");
  assert.equal(entry.citations[1].index, 2);
});

test("search_documents details restore knowledge-base chips on the turn", () => {
  const { entries } = historyToEntries(
    payload([
      assistant({
        tools: [
          {
            id: "k1",
            name: "search_documents",
            args: { query: "manual" },
            details: {
              citations: [
                {
                  index: 1,
                  kind: "kb",
                  title: "manual.pdf",
                  filename: "manual.pdf",
                  docId: "kb-1",
                  pageNo: 3,
                  titlePath: ["Chapter 1", "Overview"],
                  snippet: "Install steps.",
                },
              ],
            },
          },
        ],
        text: "Install it first [1].",
      }),
    ]),
  );
  const entry = entries[0];
  assert.equal(entry.kind, "assistant");
  if (entry.kind !== "assistant") return;
  assert.equal(entry.citations.length, 1);
  assert.equal(entry.citations[0].kind, "kb");
  assert.equal(entry.citations[0].docId, "kb-1");
  assert.equal(entry.citations[0].pageNo, 3);
});

test("a worker present and summary.files for the same file collapse to one card", () => {
  const { entries } = historyToEntries(
    payload([
      assistant({
        presented: [
          {
            path: "guji.html",
            description: "《咕叽创世纪》单文件像素复刻",
            taskId: 11,
          },
        ],
        tools: [
          {
            id: "p1",
            name: "present",
            args: { files: [{ path: "guji.html" }] },
            content: "Presented D:/work/tasks/11/guji.html",
            details: {
              files: [
                {
                  path: "D:/work/tasks/11/guji.html",
                  description: "《咕叽创世纪》像素风单文件复刻",
                },
              ],
            },
          },
        ],
      }),
    ]),
  );
  const entry = entries[0];
  assert.equal(entry.kind, "assistant");
  if (entry.kind !== "assistant") return;
  assert.deepEqual(entry.presented, [
    {
      path: "D:/work/tasks/11/guji.html",
      description: "《咕叽创世纪》像素风单文件复刻",
      taskId: 11,
    },
  ]);
});

test("a report presented file and worker summary file for the same task render once", () => {
  const { entries } = historyToEntries(
    payload([
      assistant({
        text: "done",
        taskReport: {
          taskId: 1,
          subAgentId: 2,
          subAgentName: "worker",
          task: "pelican",
          summary: "done",
          status: "completed",
        },
        presented: [
          {
            path: "C:\\Users\\SKU1\\.xgrass-chat\\workspace\\tasks\\1\\pelican-cycling.svg",
            description: "absolute",
          },
        ],
        workerSummary: {
          title: "Pelican",
          summary: "Finished.",
          files: [
            {
              path: "pelican-cycling.svg",
              description: "relative",
              taskId: 1,
            },
          ],
        },
      }),
    ]),
  );
  const entry = entries[0];
  assert.equal(entry.kind, "assistant");
  if (entry.kind !== "assistant") return;
  assert.equal(entry.presented.length, 1);
  const rendered = mergePresentedFiles(
    entry.presented,
    entry.workerSummary?.files ?? [],
  );
  assert.equal(rendered.length, 1);
  assert.equal(
    rendered[0].path,
    "C:\\Users\\SKU1\\.xgrass-chat\\workspace\\tasks\\1\\pelican-cycling.svg",
  );
  assert.equal(rendered[0].taskId, 1);
});

test("a later present call overrides the same path and keeps turn order", () => {
  const { entries } = historyToEntries(
    payload([
      assistant({
        tools: [
          {
            id: "p1",
            name: "present",
            args: {},
            details: {
              files: [
                { path: "C:/out/a.md", description: "First" },
                { path: "C:/out/b.md", description: "Second" },
              ],
            },
          },
        ],
      }),
      assistant({
        tools: [
          {
            id: "p2",
            name: "present",
            args: {},
            details: {
              files: [{ path: "C:/out/a.md", description: "Revised" }],
            },
          },
        ],
      }),
    ]),
  );
  const entry = entries[0];
  assert.equal(entry.kind, "assistant");
  if (entry.kind !== "assistant") return;
  assert.deepEqual(entry.presented, [
    { path: "C:/out/a.md", description: "Revised" },
    { path: "C:/out/b.md", description: "Second" },
  ]);
});

test("a stored plan file restores its transcript card with path and title", () => {
  const { entries } = historyToEntries(
    payload([
      assistant({
        tools: [
          {
            id: "plan-1",
            name: "exit_plan_mode",
            args: { plan: "# Ship the release\n\nTag and publish." },
            content: JSON.stringify({ approved: true }),
            details: {
              title: "Ship the release",
              path: "D:/Projects/app/.xgrass-chat/plans/ship-the-release.md",
              plan: "# Ship the release\n\nTag and publish.",
            },
          },
        ],
      }),
    ]),
  );
  const entry = entries[0];
  assert.equal(entry.kind, "assistant");
  if (entry.kind !== "assistant") return;
  assert.equal(entry.planCards.length, 1);
  assert.equal(entry.planCards[0]?.title, "Ship the release");
  assert.equal(
    entry.planCards[0]?.path,
    "D:/Projects/app/.xgrass-chat/plans/ship-the-release.md",
  );
  assert.match(entry.planCards[0]?.plan ?? "", /# Ship the release/);
});

test("an old plan payload without a path still keeps its card and body", () => {
  const { entries } = historyToEntries(
    payload([
      assistant({
        tools: [
          {
            id: "plan-old",
            name: "exit_plan_mode",
            args: { plan: "# Legacy plan\n\nUse the old flow." },
            content: JSON.stringify({ approved: false }),
          },
        ],
      }),
    ]),
  );
  const entry = entries[0];
  assert.equal(entry.kind, "assistant");
  if (entry.kind !== "assistant") return;
  assert.equal(entry.planCards[0]?.title, "Legacy plan");
  assert.equal(entry.planCards[0]?.path, undefined);
  assert.match(entry.planCards[0]?.plan ?? "", /Use the old flow/);
});

test("a revised plan card replaces the previous round", () => {
  const { entries } = historyToEntries(
    payload([
      assistant({
        tools: [
          {
            id: "plan-1",
            name: "exit_plan_mode",
            args: { plan: "# First\n\nOne." },
            details: { title: "First", path: "/plans/first.md", plan: "# First\n\nOne." },
          },
        ],
      }),
      assistant({
        tools: [
          {
            id: "plan-2",
            name: "exit_plan_mode",
            args: { plan: "# Second\n\nTwo." },
            details: { title: "Second", path: "/plans/second.md", plan: "# Second\n\nTwo." },
          },
        ],
      }),
    ]),
  );
  const entry = entries[0];
  assert.equal(entry.kind, "assistant");
  if (entry.kind !== "assistant") return;
  assert.equal(entry.planCards.length, 1);
  assert.equal(entry.planCards[0]?.title, "Second");
  assert.equal(entry.planCards[0]?.path, "/plans/second.md");
});

test("worker summaries stay attached to their own rounds", () => {
  const { entries } = historyToEntries(
    payload([
      { role: "user", text: "first", timestamp: 1 },
      assistant({
        text: "round one",
        timestamp: 2,
        workerSummary: {
          title: "Round 1",
          summary: "First done.",
          files: [{ path: "/tmp/one.md", description: "One" }],
        },
      }),
      { role: "user", text: "continue", timestamp: 3 },
      assistant({
        text: "round two",
        timestamp: 4,
        workerSummary: { title: "Round 2", summary: "Second done.", files: [] },
      }),
    ]),
  );

  assert.deepEqual(
    entries.map((entry) => entry.kind),
    ["user", "assistant", "user", "assistant"],
  );
  const first = entries[1];
  assert.equal(first.kind, "assistant");
  if (first.kind !== "assistant") return;
  assert.equal(first.workerSummary?.title, "Round 1");
  assert.equal(first.workerSummary?.summary, "First done.");
  assert.deepEqual(first.workerSummary?.files, [
    { path: "/tmp/one.md", description: "One" },
  ]);

  const second = entries[3];
  assert.equal(second.kind, "assistant");
  if (second.kind !== "assistant") return;
  assert.equal(second.workerSummary?.title, "Round 2");
  assert.equal(second.workerSummary?.summary, "Second done.");
});

test("merging consecutive assistant rows keeps the last worker summary", () => {
  const { entries } = historyToEntries(
    payload([
      assistant({
        text: "first",
        workerSummary: { title: "Early", summary: "one" },
      }),
      assistant({ text: "middle" }),
      assistant({
        text: "last",
        workerSummary: { title: "Late", summary: "two" },
      }),
    ]),
  );
  assert.equal(entries.length, 1);
  const entry = entries[0];
  assert.equal(entry.kind, "assistant");
  if (entry.kind !== "assistant") return;
  assert.equal(entry.workerSummary?.title, "Late");
  assert.equal(entry.workerSummary?.summary, "two");

  const retained = historyToEntries(
    payload([
      assistant({
        text: "first",
        workerSummary: { title: "Only", summary: "kept" },
      }),
      assistant({ text: "second" }),
    ]),
  ).entries[0];
  assert.equal(retained.kind, "assistant");
  if (retained.kind !== "assistant") return;
  assert.equal(retained.workerSummary?.summary, "kept");
});

test("a user row separates assistant turns", () => {
  const { entries } = historyToEntries(
    payload([
      assistant({ text: "一" }),
      {
        role: "user",
        text: "问",
        timestamp: 2,
      },
      assistant({ text: "二" }),
    ]),
  );

  assert.deepEqual(
    entries.map((entry) => entry.kind),
    ["assistant", "user", "assistant"],
  );
});

test("a user row restores the plan chip flag", () => {
  const { entries } = historyToEntries(
    payload([
      {
        role: "user",
        text: "整理发布步骤",
        timestamp: 9,
        plan: true,
      },
    ]),
  );

  const entry = entries[0];
  assert.equal(entry.kind, "user");
  if (entry.kind !== "user") return;
  assert.equal(entry.plan, true);
});

test("an answered question stays inside its ask_user_question step", () => {
  const { entries } = historyToEntries(
    payload([
      assistant({
        timestamp: 77,
        tools: [
          {
            id: "q1",
            name: "ask_user_question",
            args: {
              questions: [
                {
                  id: "confirm",
                  header: "确认",
                  question: "确认「富士达」？",
                  options: [{ label: "是" }],
                },
              ],
            },
            content: JSON.stringify({
              answers: [{ id: "confirm", selected: ["是"] }],
            }),
          },
        ],
      }),
    ]),
  );

  const entry = entries[0];
  assert.equal(entry.kind, "assistant");
  if (entry.kind !== "assistant") return;
  assert.equal("questions" in entry, false);
  const step = askStep(entry);
  assert.equal(step.id, "q1");
  assert.equal(step.running, false);
  assert.equal(step.args.questions instanceof Array, true);
  const result = questionFromTool(step, 77);
  assert.ok(result);
  assert.equal(result.id, "q1");
  assert.equal(result.title, "确认");
  assert.equal(result.questions[0]?.question, "确认「富士达」？");
  assert.deepEqual(result.answers, [{ id: "confirm", selected: ["是"] }]);
  assert.equal(result.skipped, false);
  assert.equal(result.timestamp, 77);
});

test("a failed ask that never opened a card stays a plain tool step", () => {
  const { entries } = historyToEntries(
    payload([
      assistant({
        tools: [
          {
            id: "q1",
            name: "ask_user_question",
            args: {
              questions: [{ id: "city", question: "查哪个城市的天气？" }],
            },
            content: "NO_SUBAGENT_QUESTION",
            isError: true,
          },
        ],
      }),
    ]),
  );

  const entry = entries[0];
  assert.equal(entry.kind, "assistant");
  if (entry.kind !== "assistant") return;
  assert.equal(questionFromTool(askStep(entry), 0), null);
});

test("a skipped question stays inside its step across a reload", () => {
  const { entries } = historyToEntries(
    payload([
      assistant({
        tools: [
          {
            id: "q1",
            name: "ask_user_question",
            args: {
              questions: [{ id: "confirm", question: "继续吗？" }],
            },
            content: JSON.stringify({ answers: [{ id: "confirm", selected: [] }] }),
          },
        ],
      }),
    ]),
  );

  const entry = entries[0];
  assert.equal(entry.kind, "assistant");
  if (entry.kind !== "assistant") return;
  assert.equal(questionFromTool(askStep(entry), 0)?.skipped, true);
});

test("a cancelled question still renders a skipped answer", () => {
  const { entries } = historyToEntries(
    payload([
      assistant({
        tools: [
          {
            id: "q1",
            name: "ask_user_question",
            args: {
              questions: [{ id: "confirm", question: "继续吗？" }],
            },
            content: "question was cancelled",
            isError: true,
          },
        ],
      }),
    ]),
  );

  const entry = entries[0];
  assert.equal(entry.kind, "assistant");
  if (entry.kind !== "assistant") return;
  const result = questionFromTool(askStep(entry), 0);
  assert.equal(result?.skipped, true);
  assert.deepEqual(result?.answers, []);
});


test("a stored job becomes a bash tool step in the process", () => {
  const { entries } = historyToEntries({
    messages: [
      assistant({ text: "跑测试", timestamp: 1 }),
      {
        role: "job",
        jobId: "bash-1",
        jobKind: "bash",
        label: "npm test",
        status: "completed",
        output: "all green",
        timestamp: 42,
      },
    ],
    schedules: [],
  });

  assert.deepEqual(
    entries.map((entry) => entry.kind),
    ["assistant"],
  );
  const entry = entries[0];
  if (entry.kind !== "assistant") return;
  const block = entry.blocks[entry.blocks.length - 1];
  assert.equal(block.kind, "process");
  if (block.kind !== "process") return;
  const step = block.steps[0];
  assert.equal(step.kind, "tool");
  if (step.kind !== "tool") return;
  assert.equal(step.name, "bash");
  assert.equal(step.id, "bash-1");
  assert.equal(step.title, "npm test");
  assert.equal(step.content, "all green");
  assert.equal(step.running, false);
  assert.equal(step.isError, false);
});

test("a job without a stored assistant opens a process-only row", () => {
  const { entries } = historyToEntries({
    messages: [
      {
        role: "job",
        jobId: "bash-1",
        jobKind: "bash",
        label: "npm test",
        status: "failed",
        output: "boom",
        timestamp: 42,
      },
      assistant({ text: "任务失败", timestamp: 43 }),
    ],
    schedules: [],
  });

  assert.deepEqual(
    entries.map((entry) => entry.kind),
    ["assistant"],
  );
  const entry = entries[0];
  if (entry.kind !== "assistant") return;
  assert.deepEqual(
    entry.blocks.map((block) => block.kind),
    ["process", "text"],
  );
  const block = entry.blocks[0];
  assert.equal(block.kind, "process");
  if (block.kind !== "process") return;
  const step = block.steps[0];
  assert.equal(step.kind, "tool");
  if (step.kind !== "tool") return;
  assert.equal(step.isError, true);
  assert.equal(step.content, "boom");
});

test("replayed session stats reach the footer", () => {
  const { stats } = historyToEntries({
    messages: [],
    schedules: [],
    stats: {
      turns: 2,
      steps: 3,
      llmMs: 1300,
      ttftMs: 200,
      ttftSteps: 2,
      decodeMs: 750,
      decodeTokens: 60,
      inputTokens: 130,
      cacheReadTokens: 120,
      cacheWriteTokens: 10,
      outputTokens: 60,
      pressureTokens: 2560,
      contextWindow: 128000,
      systemTokens: 1600,
      toolsTokens: 8200,
      messageTokens: 7700,
      skillsTokens: 240,
      mcpTokens: 510,
      subagentTokens: 330,
    },
  });

  assert.equal(stats.turns, 2);
  assert.equal(stats.steps, 3);
  assert.equal(stats.decodeTokens, 60);
  assert.equal(stats.pressureTokens, 2560);
  assert.equal(stats.contextWindow, 128000);
  assert.equal(stats.systemTokens, 1600);
  assert.equal(stats.toolsTokens, 8200);
  assert.equal(stats.messageTokens, 7700);
  assert.equal(stats.skillsTokens, 240);
  assert.equal(stats.mcpTokens, 510);
  assert.equal(stats.subagentTokens, 330);
  // A reloaded session keeps the same turn cursor, so a reconnect mid-turn
  // does not count that turn twice.
  assert.equal(stats.lastTurn, 2);
});

test("a compact checkpoint becomes a folded transcript entry", () => {
  const { entries } = historyToEntries(
    payload([
      { role: "user", text: "before", timestamp: 1 },
      { role: "compact", timestamp: 2, count: 9, summary: "earlier work" },
      assistant({ text: "after", timestamp: 3 }),
    ]),
  );
  assert.equal(entries[0]?.kind, "user");
  const compact = entries[1];
  assert.equal(compact?.kind, "compact");
  if (compact?.kind !== "compact") throw new Error("not compact");
  assert.equal(compact.count, 9);
  assert.equal(compact.summary, "earlier work");
  assert.equal(compact.timestamp, 2);
  assert.equal(entries[2]?.kind, "assistant");
});

test("a compact checkpoint stored after the round sits above the reply", () => {
  const { entries } = historyToEntries(
    payload([
      { role: "user", text: "你好", timestamp: 1 },
      assistant({ text: "有事随时说", timestamp: 2 }),
      { role: "compact", timestamp: 3, count: 48, summary: "earlier work" },
    ]),
  );
  assert.deepEqual(
    entries.map((entry) => entry.kind),
    ["user", "compact", "assistant"],
  );
  const compact = entries[1];
  assert.equal(compact?.kind, "compact");
  if (compact?.kind !== "compact") throw new Error("not compact");
  assert.equal(compact.count, 48);
});

test("duplicate compact checkpoints on the same fold collapse to one row", () => {
  const { entries } = historyToEntries(
    payload([
      { role: "compact", timestamp: 2, count: 5, summary: "same fold" },
      { role: "compact", timestamp: 3, count: 5, summary: "same fold" },
    ]),
  );
  assert.equal(entries.length, 1);
  assert.equal(entries[0]?.kind, "compact");
  if (entries[0]?.kind === "compact") {
    assert.equal(entries[0].count, 5);
  }
});

test("an older page prepends in order without colliding ids", () => {
  const olderPage = historyToEntries(
    {
      ...payload([
        { role: "user", text: "older prompt", timestamp: 1 },
        assistant({ text: "older reply", timestamp: 2 }),
      ]),
      hasMore: false,
      beforeSeq: 1,
    },
    "older-3",
  );
  const bootPage = historyToEntries(
    payload([
      { role: "compact", timestamp: 3, count: 2, summary: "earlier work" },
      { role: "user", text: "newer prompt", timestamp: 4 },
    ]),
  );
  const combined = [...olderPage.entries, ...bootPage.entries];
  assert.deepEqual(
    combined.map((entry) =>
      entry.kind === "user" ? entry.text : entry.kind,
    ),
    ["older prompt", "assistant", "compact", "newer prompt"],
  );
  const ids = combined.map((entry) => entry.id);
  assert.equal(new Set(ids).size, ids.length);
});

test("worker summary snapshots keep their own citations across resumed rounds", () => {
  const { entries } = historyToEntries(
    payload([
      { role: "user", text: "first", timestamp: 1 },
      assistant({
        text: "round one",
        timestamp: 2,
        workerSummary: {
          title: "Round 1",
          summary: "First [1].",
          files: [],
          citations: [{ index: 1, kind: "web", url: "https://old.test/1" }],
        },
      }),
      { role: "user", text: "continue", timestamp: 3 },
      assistant({
        text: "round two",
        timestamp: 4,
        workerSummary: {
          title: "Round 2",
          summary: "Second [1].",
          files: [],
          citations: [{ index: 1, kind: "kb", docId: "kb-1", pageNo: 2 }],
        },
      }),
    ]),
  );
  const first = entries[1];
  const second = entries[3];
  assert.equal(first.kind, "assistant");
  assert.equal(second.kind, "assistant");
  if (first.kind !== "assistant" || second.kind !== "assistant") return;
  assert.equal(first.workerSummary?.citations?.[0]?.url, "https://old.test/1");
  assert.equal(second.workerSummary?.citations?.[0]?.url, undefined);
  assert.equal(second.workerSummary?.citations?.[0]?.docId, "kb-1");
});
