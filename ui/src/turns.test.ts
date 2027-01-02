import test from "node:test";
import assert from "node:assert/strict";
import { addContextUsage, hasMetrics } from "./metrics.ts";
import {
  addTaskCard,
  addTaskReport,
  absorbTrailingReportOnly,
  appendText,
  appendThinking,
  applyContextUsage,
  applyDoneUsage,
  applyLiveSnapshot,
  applyTaskPreviewMessage,
  applyTaskReportEvent,
  applySubagent,
  applyTodo,
  applyUserEvent,
  mergeUserAttachments,
  assistantSteps,
  assistantText,
  bindQuestionAsk,
  continueLatestAssistant,
  dismissApproval,
  dropEmptyLiveAssistants,
  newAssistant,
  reopenLiveAssistant,
  settleAssistant,
  settleLiveAssistants,
  settleQuestionAsk,
  settleSubagent,
  startContinuedTurn,
  startThinking,
  startTool,
  startTurn,
  updateTaskCard,
  withLatestAssistant,
  withLiveAssistant,
} from "./turns.ts";
import type { AssistantEntry, Entry, LiveSnapshotEvent, ToolStep } from "./types";
import { buildAnswerCitations } from "./citations.ts";

const usage = {
  input_tokens: 16274,
  output_tokens: 302,
  first_token_ms: 198,
  decode_ms: 1970,
};

function assistantAt(entries: Entry[], index: number): AssistantEntry {
  const entry = entries[index];
  assert.equal(entry.kind, "assistant");
  return entry as AssistantEntry;
}

test("usage that lands after done still reaches the settled turn", () => {
  const settled = { ...newAssistant(), live: false, finalized: true };
  const next = withLatestAssistant([settled], (assistant) =>
    applyContextUsage(assistant, usage),
  );

  assert.equal(next.length, 1);
  const assistant = assistantAt(next, 0);
  assert.deepEqual(assistant.metrics, {
    inputTokens: 16274,
    outputTokens: 302,
    cacheReadTokens: 0,
    cacheWriteTokens: 0,
    totalTokens: 16576,
    firstTokenMs: 198,
    decodeMs: 1970,
  });
  assert.equal(hasMetrics(assistant.metrics), true);
  assert.equal(assistant.metrics?.firstTokenMs, 198);
});

test("a late note never opens a new turn", () => {
  const next = withLatestAssistant([], (assistant) => assistant);
  assert.deepEqual(next, []);
});

test("the live turn wins while one exists", () => {
  const settled = { ...newAssistant(), live: false, finalized: true };
  const live = newAssistant();
  const next = withLatestAssistant([settled, live], (assistant) =>
    applyContextUsage(assistant, usage),
  );

  assert.equal(next.length, 2);
  assert.equal(assistantAt(next, 0).metrics, undefined);
  assert.equal(hasMetrics(assistantAt(next, 1).metrics), true);
});

test("a late context still fills a settled turn that has no metrics", () => {
  const settled = { ...newAssistant(), live: false, finalized: true };
  const next = withLatestAssistant([settled], (assistant) =>
    applyContextUsage(assistant, usage),
  );
  assert.equal(hasMetrics(assistantAt(next, 0).metrics), true);
});

test("a settled row with metrics ignores a duplicate context note", () => {
  const settled = {
    ...newAssistant(),
    live: false,
    finalized: true,
    metrics: addContextUsage(undefined, usage),
  };
  const next = withLatestAssistant([settled], (assistant) =>
    applyContextUsage(assistant, usage),
  );
  assert.deepEqual(assistantAt(next, 0).metrics, settled.metrics);
});

test("a live turn still accumulates a second context note", () => {
  const live = applyContextUsage(newAssistant(), {
    input_tokens: 100,
    output_tokens: 20,
    first_token_ms: 150,
    decode_ms: 400,
  });
  const next = applyContextUsage(live, {
    input_tokens: 200,
    output_tokens: 30,
    first_token_ms: 90,
    decode_ms: 600,
  });
  assert.deepEqual(next.metrics, {
    inputTokens: 300,
    outputTokens: 50,
    cacheReadTokens: 0,
    cacheWriteTokens: 0,
    totalTokens: 350,
    firstTokenMs: 150,
    decodeMs: 1000,
  });
});

test("done usage fills only when the turn still has no token total", () => {
  const empty = { ...newAssistant(), live: false, finalized: true };
  const filled = applyDoneUsage(empty, usage);
  assert.equal(hasMetrics(filled.metrics), true);

  const already = applyDoneUsage(filled, {
    input_tokens: 1,
    output_tokens: 1,
    first_token_ms: 10,
    decode_ms: 10,
  });
  assert.deepEqual(already.metrics, filled.metrics);
});

test("a done with no usage fields leaves the row untouched", () => {
  const empty = { ...newAssistant(), live: false, finalized: true };
  const filled = applyDoneUsage(empty, {});
  assert.equal(filled.metrics, undefined);
});

test("a provider-only done never stamps a zero-token chip", () => {
  const empty = { ...newAssistant(), live: false, finalized: true };
  const filled = applyDoneUsage(empty, {
    provider: "opencode-go",
    model: "deepseek-v4.1-flash",
  });
  assert.equal(filled.metrics, undefined);
});

test("an all-zero done never wipes the local numbers", () => {
  const local = applyContextUsage(newAssistant(), {
    input_tokens: 120,
    output_tokens: 8,
  });
  const settled = applyDoneUsage(
    { ...local, live: false, finalized: true },
    { total_tokens: 0, output_tokens: 0 },
  );
  assert.deepEqual(settled.metrics, local.metrics);
  assert.equal(settled.metrics?.inputTokens, 120);
  assert.equal(settled.metrics?.outputTokens, 8);
});

function assistantWith(step: ToolStep): AssistantEntry {
  return {
    ...newAssistant(),
    blocks: [{ kind: "process", id: "p1", steps: [step] }],
  };
}

function firstTool(assistant: AssistantEntry): ToolStep {
  const block = assistant.blocks[0];
  assert.equal(block.kind, "process");
  const step = (block as { steps: ToolStep[] }).steps[0];
  assert.equal(step.kind, "tool");
  return step;
}

test("todo events fill the checklist on the todo_write card", () => {
  const assistant = assistantWith({
    kind: "tool",
    id: "t1",
    name: "todo_write",
    args: { todos: [{ id: "a", content: "one", status: "pending" }] },
    content: "",
    isError: false,
    running: true,
  });
  const next = applyTodo(assistant, [
    { id: "a", content: "one", status: "completed" },
    { id: "b", content: "two", status: "in_progress" },
  ]);
  assert.deepEqual(firstTool(next).todos, [
    { id: "a", content: "one", status: "completed" },
    { id: "b", content: "two", status: "in_progress" },
  ]);
});

test("dispatch_task cards are added once and updated by task id", () => {
  let assistant = assistantWith({
    kind: "tool",
    id: "t1",
    name: "dispatch_task",
    args: { sub_agent_id: 1, task: "write a report" },
    content: "queued",
    isError: false,
    running: false,
  });
  assistant = addTaskCard(assistant, {
    taskId: 7,
    sessionId: "s1",
    subAgentId: 1,
    subAgentName: "agent-1",
    classId: 2,
    className: "worker",
    task: "write a report",
    status: "running",
  });
  assistant = addTaskCard(assistant, {
    taskId: 7,
    sessionId: "s1",
    subAgentId: 1,
    subAgentName: "agent-1",
    classId: 2,
    className: "worker",
    task: "write a report",
    status: "waiting_user",
  });
  assert.equal(assistant.taskCards.length, 1);
  assert.equal(assistant.taskCards[0]?.status, "waiting_user");
  const settled = updateTaskCard(assistant, 7, { status: "completed" });
  assert.equal(settled.taskCards[0]?.status, "completed");
});

test("a terminal task card ignores late working and waiting_user status patches", () => {
  for (const terminal of ["interrupted", "completed", "failed"] as const) {
    let assistant = addTaskCard(newAssistant(), {
      taskId: 7,
      sessionId: "s1",
      subAgentId: 1,
      subAgentName: "agent-1",
      classId: 2,
      className: "worker",
      task: "open the app",
      status: terminal,
    });
    assistant = updateTaskCard(assistant, 7, { status: "working" });
    assert.equal(assistant.taskCards[0]?.status, terminal);
    assistant = updateTaskCard(assistant, 7, {
      status: "waiting_user",
      capability: "cua",
      capabilityActive: true,
      capabilityApp: "Calculator",
    });
    assert.equal(assistant.taskCards[0]?.status, terminal);
    // Live capability badges still refresh on a settled card.
    assert.equal(assistant.taskCards[0]?.capability, "cua");
    assert.equal(assistant.taskCards[0]?.capabilityActive, true);
    assert.equal(assistant.taskCards[0]?.capabilityApp, "Calculator");
  }
});

test("a live working card still accepts status changes", () => {
  let assistant = addTaskCard(newAssistant(), {
    taskId: 7,
    sessionId: "s1",
    subAgentId: 1,
    subAgentName: "agent-1",
    classId: 2,
    className: "worker",
    task: "open the app",
    status: "running",
  });
  assistant = updateTaskCard(assistant, 7, { status: "working" });
  assert.equal(assistant.taskCards[0]?.status, "working");
  assistant = updateTaskCard(assistant, 7, { status: "interrupted" });
  assert.equal(assistant.taskCards[0]?.status, "interrupted");
});

test("approval dismiss removes only the dismissed request from the overlay queue", () => {
  const queue = [
    {
      requestId: "req-1",
      toolName: "电脑操作",
      permissions: "desktop",
      justification: "任务「t」请求操作应用 Calculator。",
    },
    {
      requestId: "req-2",
      toolName: "浏览器",
      permissions: "https://example.com",
      justification: "任务「t」请求访问 https://example.com。",
    },
  ];
  const next = dismissApproval(queue, "req-1");
  assert.deepEqual(
    next.map((item) => item.requestId),
    ["req-2"],
  );
  assert.equal(dismissApproval(next, "missing"), next);
});

test("a task update for an unknown task id is a no-op", () => {
  const assistant = assistantWith({
    kind: "tool",
    id: "t1",
    name: "read",
    args: {},
    content: "",
    isError: false,
    running: false,
  });
  const next = updateTaskCard(assistant, 99, { status: "completed" });
  assert.equal(next, assistant);
});

test("a completed report adds its own card and never touches the dispatch cards", () => {
  const dispatched = addTaskCard(newAssistant(), {
    taskId: 7,
    sessionId: "s1",
    subAgentId: 1,
    subAgentName: "agent-1",
    classId: 2,
    className: "worker",
    task: "续写《凡人修仙传》",
    status: "running",
  });
  const withReport = addTaskReport(dispatched, {
    taskId: 7,
    subAgentId: 1,
    subAgentName: "agent-1",
    task: "续写《凡人修仙传》",
    title: "凡人修仙传·续章",
    summary: "第七卷 · 灵隐残碑",
    status: "completed",
  });
  assert.equal(withReport.taskCards.length, 1);
  assert.equal(withReport.taskCards[0], dispatched.taskCards[0]);
  assert.equal(withReport.taskCards[0]?.status, "running");
  assert.deepEqual(
    withReport.taskReports.map((report) => report.taskId),
    [7],
  );

  // A duplicate report for the same task refreshes the card instead of stacking.
  const updated = addTaskReport(withReport, {
    taskId: 7,
    subAgentId: 1,
    subAgentName: "agent-1",
    task: "续写《凡人修仙传》",
    summary: "改过的摘要",
    status: "failed",
  });
  assert.equal(updated.taskReports.length, 1);
  assert.equal(updated.taskReports[0]?.summary, "改过的摘要");
  assert.equal(updated.taskReports[0]?.status, "failed");
  assert.equal(updated.taskCards[0]?.status, "running");
});

test("worker text and tools never fold into the main dispatch row", () => {
  let assistant = assistantWith({
    kind: "tool",
    id: "t1",
    name: "dispatch_task",
    args: { sub_agent_id: 1, task: "check the weather" },
    content: "queued",
    isError: false,
    running: false,
  });
  // The spawn descriptor binds the child to the delegation card.
  assistant = applySubagent(assistant, {
    name: "agent-1",
    childId: "child-1",
    status: "working",
  });
  assert.equal(firstTool(assistant).subagent?.childId, "child-1");

  assistant = applySubagent(assistant, {
    name: "agent-1",
    status: "working",
    event: "text-delta",
    text: "I fetched the weather",
  });
  assistant = applySubagent(assistant, {
    name: "agent-1",
    status: "working",
    event: "tool-start",
    tool: "bash",
  });
  assistant = applySubagent(assistant, {
    name: "agent-1",
    status: "working",
    event: "tool-end",
    tool: "bash",
  });
  const trace = firstTool(assistant).subagent;
  assert.equal(trace?.text, "");
  assert.deepEqual(trace?.tools, []);

  // Turn end still updates the card's status and stop reason.
  assistant = applySubagent(assistant, {
    name: "agent-1",
    status: "sleeping",
    event: "turn-end",
    reason: "completed",
  });
  const ended = firstTool(assistant).subagent;
  assert.equal(ended?.status, "sleeping");
  assert.equal(ended?.reason, "completed");

  // Settlement keeps working and shows the closing message.
  assistant = settleSubagent(assistant, {
    name: "agent-1",
    closingMessage: "Beijing is sunny",
    stopReason: "completed",
  });
  const settled = firstTool(assistant).subagent;
  assert.equal(settled?.status, "inactive");
  assert.equal(settled?.text, "Beijing is sunny");
});

test("a pending question binds to the running ask_user_question row", () => {
  const assistant = assistantWith({
    kind: "tool",
    id: "q1",
    name: "ask_user_question",
    args: { questions: [{ id: "city", question: "查哪个城市？" }] },
    content: "",
    isError: false,
    running: true,
  });
  const ask = {
    requestId: "request-1",
    questions: [{ id: "city", question: "查哪个城市？" }],
  };
  const next = bindQuestionAsk(assistant, ask);
  assert.deepEqual(firstTool(next).ask, ask);
});

test("question binding ignores settled rows and other tools", () => {
  const settled = assistantWith({
    kind: "tool",
    id: "q1",
    name: "ask_user_question",
    args: {},
    content: "question was cancelled",
    isError: true,
    running: false,
  });
  const ask = { requestId: "request-1", questions: [] };
  assert.equal(bindQuestionAsk(settled, ask), settled);

  const read = assistantWith({
    kind: "tool",
    id: "r1",
    name: "read",
    args: {},
    content: "",
    isError: false,
    running: true,
  });
  assert.equal(bindQuestionAsk(read, ask), read);
});

test("answering settles the inline row with the selected answers", () => {
  let assistant = assistantWith({
    kind: "tool",
    id: "q1",
    name: "ask_user_question",
    args: { questions: [{ id: "city", question: "哪个城市？" }] },
    content: "",
    isError: false,
    running: true,
  });
  assistant = bindQuestionAsk(assistant, {
    requestId: "request-1",
    questions: [{ id: "city", question: "哪个城市？" }],
  });
  const answers = [{ id: "city", selected: ["北京"] }];
  const step = firstTool(settleQuestionAsk(assistant, answers));
  assert.equal(step.running, false);
  assert.equal(step.ask, undefined);
  assert.equal(step.isError, false);
  assert.deepEqual(JSON.parse(step.content), { answers });
});

test("cancelling settles the inline row as skipped", () => {
  const assistant = assistantWith({
    kind: "tool",
    id: "q1",
    name: "ask_user_question",
    args: { questions: [{ id: "city", question: "哪个城市？" }] },
    content: "",
    isError: false,
    running: true,
  });
  const step = firstTool(settleQuestionAsk(assistant, null));
  assert.equal(step.running, false);
  assert.equal(step.isError, true);
  assert.equal(step.content, "question was cancelled");
});

test("a zero-token done still keeps route and timing", () => {
  const empty = { ...newAssistant(), live: false, finalized: true };
  const filled = applyDoneUsage(empty, {
    total_tokens: 0,
    output_tokens: 0,
    provider: "deepseek",
    model: "deepseek-chat",
    first_token_ms: 120,
  });
  assert.equal(filled.metrics?.provider, "deepseek");
  assert.equal(filled.metrics?.model, "deepseek-chat");
  assert.equal(filled.metrics?.firstTokenMs, 120);
  assert.equal(filled.metrics?.totalTokens, 0);
});

test("preview live events resume the settled row instead of opening another", () => {
  const settled: AssistantEntry = {
    ...newAssistant(),
    live: false,
    finalized: true,
    startedAt: 1000,
  };
  const next = continueLatestAssistant([settled], (assistant) =>
    startContinuedTurn(assistant),
  );
  assert.equal(next.length, 1);
  const assistant = assistantAt(next, 0);
  assert.equal(assistant.id, settled.id);
  assert.equal(assistant.live, true);
  assert.equal(assistant.finalized, false);
  assert.equal(assistant.startedAt, 1000);
});

test("reopening a live assistant drops a stale interrupted stop reason", () => {
  const orphaned: AssistantEntry = {
    ...newAssistant(),
    live: false,
    finalized: true,
    stopReason: "interrupted",
  };
  const reopened = reopenLiveAssistant(orphaned);
  assert.equal(reopened.live, true);
  assert.equal(reopened.finalized, false);
  assert.equal(reopened.stopReason, undefined);

  const continued = continueLatestAssistant([orphaned], (assistant) => assistant);
  assert.equal(assistantAt(continued, 0).stopReason, undefined);

  const alreadyLive: AssistantEntry = {
    ...newAssistant(),
    live: true,
    finalized: false,
    stopReason: "interrupted",
  };
  assert.equal(reopenLiveAssistant(alreadyLive).stopReason, undefined);
});

test("preview live events create a row when the overlay has none", () => {
  const next = continueLatestAssistant([], (assistant) => assistant);
  assert.equal(next.length, 1);
  assert.equal(assistantAt(next, 0).live, true);
});

test("a later lead round without a reply stays in the same process group", () => {
  let assistant = startTool(newAssistant(), {
    kind: "tool",
    id: "t1",
    name: "bash",
    args: { command: "date" },
    content: "done",
    isError: false,
    running: false,
    details: null,
  });
  assistant = {
    ...assistant,
    live: false,
    finalized: true,
  };
  const next = continueLatestAssistant([assistant], (current) =>
    appendThinking(startTurn(current), "下一轮"),
  );
  const resumed = assistantAt(next, 0);
  assert.deepEqual(
    resumed.blocks.map((block) => block.kind),
    ["process"],
  );
  const process = resumed.blocks[0];
  assert.equal(process?.kind, "process");
  if (process?.kind === "process") {
    assert.equal(process.steps.length, 2);
    assert.equal(process.steps[0]?.kind, "tool");
    assert.equal(process.steps[1]?.kind, "thinking");
  }
});

test("a later preview round opens a new process group after tools", () => {
  let assistant = startTool(newAssistant(), {
    kind: "tool",
    id: "t1",
    name: "bash",
    args: { command: "date" },
    content: "done",
    isError: false,
    running: false,
    details: null,
  });
  assistant = {
    ...assistant,
    live: false,
    finalized: true,
  };
  const next = continueLatestAssistant([assistant], (current) =>
    appendThinking(startContinuedTurn(current), "下一轮"),
  );
  const resumed = assistantAt(next, 0);
  // Empty text is only a group separator; AssistantView drops it when drawing.
  assert.deepEqual(
    resumed.blocks.map((block) => block.kind),
    ["process", "text", "process"],
  );
  const second = resumed.blocks[2];
  assert.equal(second?.kind, "process");
  if (second?.kind === "process") {
    assert.equal(second.steps[0]?.kind, "thinking");
  }
});

test("a user row after the settled assistant opens a fresh assistant for the next round", () => {
  const settled = { ...newAssistant(), live: false, finalized: true };
  const entries: Entry[] = [
    settled,
    {
      kind: "user",
      id: "user-1",
      text: "改成先检查明天的安排",
      timestamp: 1,
      attachments: [],
    },
  ];
  const next = continueLatestAssistant(entries, (assistant) =>
    startContinuedTurn(assistant),
  );
  assert.equal(next.length, 3);
  assert.equal(next[1].kind, "user");
  // The cut-off reply stays settled; the new round lives below the user row.
  const first = assistantAt(next, 0);
  assert.equal(first.live, false);
  assert.equal(first.finalized, true);
  const second = assistantAt(next, 2);
  assert.equal(second.live, true);
  assert.notEqual(second.id, first.id);
  // The new row is timed from the user prompt, not from subscribe time.
  assert.equal(second.startedAt, 1);
});

test("a live assistant above a trailing user settles when the next round starts", () => {
  let live = startThinking(newAssistant());
  live = appendThinking(live, "old thought");
  const entries: Entry[] = [
    live,
    { kind: "user", id: "u-next", text: "next round", timestamp: 123 },
  ];
  const next = withLiveAssistant(
    entries,
    (assistant) => {
      const started = startThinking(assistant);
      return appendThinking(started, "new thought");
    },
    false,
  );
  assert.equal(next.length, 3);
  const old = assistantAt(next, 0);
  assert.equal(old.live, false);
  assert.equal(old.finalized, true);
  const oldThinking = assistantSteps(old).find((step) => step.kind === "thinking");
  assert.equal(oldThinking?.kind, "thinking");
  if (oldThinking?.kind === "thinking") assert.equal(oldThinking.running, false);
  assert.equal(next[1].kind, "user");
  const fresh = assistantAt(next, 2);
  assert.equal(fresh.live, true);
  assert.equal(fresh.finalized, false);
  assert.notEqual(fresh.id, old.id);
  const freshThinking = assistantSteps(fresh).find((step) => step.kind === "thinking");
  assert.equal(freshThinking?.kind, "thinking");
  if (freshThinking?.kind === "thinking") {
    assert.equal(freshThinking.running, true);
    assert.equal(freshThinking.text, "new thought");
  }
});

test("a busy snapshot does not hydrate a live row above a trailing user", () => {
  let live = startThinking(newAssistant());
  live = appendThinking(live, "old thought");
  const entries: Entry[] = [
    live,
    { kind: "user", id: "u-next", text: "next round", timestamp: 456 },
  ];
  const next = applyLiveSnapshot(entries, {
    type: "live-snapshot",
    busy: true,
    turn: 2,
    thinking: "x",
    text: "",
    tools: [],
    approvals: [],
    questions: [],
    plan_reviews: [],
    compaction: false,
  });
  assert.equal(next.length, 3);
  const old = assistantAt(next, 0);
  assert.equal(old.live, false);
  assert.equal(old.finalized, true);
  const oldThinking = assistantSteps(old).find((step) => step.kind === "thinking");
  if (oldThinking?.kind === "thinking") assert.equal(oldThinking.running, false);
  assert.equal(next[1].kind, "user");
  const fresh = assistantAt(next, 2);
  assert.equal(fresh.live, true);
  assert.notEqual(fresh.id, old.id);
  const freshThinking = assistantSteps(fresh).find((step) => step.kind === "thinking");
  assert.equal(freshThinking?.kind, "thinking");
  if (freshThinking?.kind === "thinking") assert.equal(freshThinking.text, "x");
});

test("withLiveAssistant create=false never opens a ghost row when no live turn exists", () => {
  const settled: Entry = { ...newAssistant(), live: false, finalized: true };
  const entries: Entry[] = [settled];
  const next = withLiveAssistant(
    entries,
    (assistant) =>
      startTool(assistant, {
        kind: "tool",
        id: "t1",
        name: "bash",
        args: {},
        content: "",
        isError: false,
        running: true,
      }),
    false,
  );
  assert.equal(next, entries);
  assert.equal(next.length, 1);
  assert.equal(assistantAt(next, 0).live, false);

  const empty: Entry[] = [];
  assert.deepEqual(
    withLiveAssistant(empty, (assistant) => startThinking(assistant), false),
    [],
  );
});

test("dropEmptyLiveAssistants only removes empty live rows", () => {
  const emptyLive = newAssistant();
  const thinking = startThinking(newAssistant());
  const withText = appendText(newAssistant(), "hello");
  const withTool = startTool(newAssistant(), {
    kind: "tool",
    id: "t1",
    name: "bash",
    args: {},
    content: "",
    isError: false,
    running: true,
  });
  const settledEmpty: Entry = { ...newAssistant(), live: false, finalized: true };
  const settledWithContent: Entry = {
    ...appendText(newAssistant(), "done"),
    live: false,
    finalized: true,
  };
  const liveWithError: Entry = { ...newAssistant(), error: "send failed" };
  const entries: Entry[] = [
    emptyLive,
    thinking,
    withText,
    withTool,
    settledEmpty,
    settledWithContent,
    liveWithError,
  ];
  const next = dropEmptyLiveAssistants(entries);
  assert.deepEqual(
    next.map((entry) => (entry as AssistantEntry).id),
    [
      thinking.id,
      withText.id,
      withTool.id,
      (settledEmpty as AssistantEntry).id,
      (settledWithContent as AssistantEntry).id,
      (liveWithError as AssistantEntry).id,
    ],
  );
  assert.equal(next.includes(emptyLive), false);
  assert.equal(next.includes(settledEmpty), true);

  const stable: Entry[] = [thinking, withText, settledEmpty];
  assert.equal(dropEmptyLiveAssistants(stable), stable);
});

test("a report attaches to the live wait-mode turn instead of a second round", () => {
  const dispatch = addTaskCard(newAssistant(), {
    taskId: 7,
    sessionId: "s1",
    subAgentId: 1,
    subAgentName: "agent-1",
    classId: 2,
    className: "worker",
    task: "write a report",
    status: "running",
  });
  const next = applyTaskReportEvent([dispatch], {
    taskId: 7,
    status: "completed",
    report: {
      taskId: 7,
      subAgentId: 1,
      subAgentName: "agent-1",
      task: "write a report",
      summary: "report summary",
      status: "completed",
    },
  });
  assert.equal(next.length, 1);
  const row = assistantAt(next, 0);
  assert.equal(row.id, dispatch.id);
  assert.equal(row.taskCards[0]?.status, "completed");
  assert.equal(row.taskReports[0]?.taskId, 7);
  assert.equal(row.live, true);
});

test("a report stamps its task id onto presented files", () => {
  const dispatch = addTaskCard(newAssistant(), {
    taskId: 7,
    subAgentId: 1,
    subAgentName: "agent-1",
    classId: 2,
    className: "worker",
    task: "write a report",
    status: "running",
  });
  const next = applyTaskReportEvent([dispatch], {
    taskId: 7,
    status: "completed",
    files: [{ path: "/tmp/out.md", description: "Report" }],
  });
  const row = assistantAt(next, 0);
  assert.deepEqual(row.presented, [
    { path: "/tmp/out.md", description: "Report", taskId: 7 },
  ]);
});

test("a continue-mode report is absorbed into the next lead turn", () => {
  const dispatch = {
    ...addTaskCard(newAssistant(), {
      taskId: 7,
      subAgentId: 1,
      subAgentName: "agent-1",
      task: "write a report",
      status: "completed",
    }),
    live: false,
    finalized: true,
  };
  const reported = applyTaskReportEvent([dispatch], {
    taskId: 7,
    status: "completed",
    report: {
      taskId: 7,
      subAgentId: 1,
      subAgentName: "agent-1",
      task: "write a report",
      summary: "report summary",
      status: "completed",
    },
  });
  assert.equal(reported.length, 2);
  const absorbed = absorbTrailingReportOnly(reported, (assistant) =>
    startTurn(assistant),
  );
  assert.equal(absorbed.length, 2);
  const reply = assistantAt(absorbed, 1);
  assert.equal(reply.taskReports[0]?.taskId, 7);
  assert.equal(reply.live, true);
  assert.equal(assistantAt(absorbed, 0).taskReports.length, 0);
});

test("user event dedupes the sender's optimistic row and inserts for peers", () => {
  const local: Entry = {
    kind: "user",
    id: "local-1",
    text: "hello",
    timestamp: Date.now(),
  };
  const painted: Entry[] = [local, newAssistant()];
  const deduped = applyUserEvent(painted, {
    id: "server-1",
    text: "hello",
    plan: true,
  });
  assert.equal(deduped.length, 2);
  const row = deduped[0];
  assert.equal(row.kind, "user");
  if (row.kind === "user") {
    assert.equal(row.id, "local-1");
    assert.equal(row.serverId, "server-1");
    assert.equal(row.plan, true);
  }
  assert.equal(assistantAt(deduped, 1).live, true);
  // A repeated delivery of the same server id is a no-op.
  assert.equal(applyUserEvent(deduped, { id: "server-1", text: "hello" }), deduped);

  // Another client has no local row: it appends one with the server id.
  const inserted = applyUserEvent([], {
    id: "server-2",
    text: "hi",
    attachments: [{ name: "a.txt", path: "/tmp/a.txt" }],
    plan: false,
  });
  assert.equal(inserted.length, 1);
  const peer = inserted[0];
  assert.equal(peer.kind, "user");
  if (peer.kind === "user") {
    assert.equal(peer.id, "server-2");
    assert.equal(peer.serverId, "server-2");
    assert.equal(peer.text, "hi");
    assert.equal(peer.attachments?.[0]?.name, "a.txt");
  }
});

test("user event fills the optimistic attachment path from the server", () => {
  const merged = mergeUserAttachments(
    [{ name: "clip.mp4", path: "", previewUrl: "blob:pending" }],
    [{ name: "clip.mp4", path: "C:\\uploads\\clip.mp4", size: 42 }],
  );
  assert.equal(merged?.[0].path, "C:\\uploads\\clip.mp4");
  assert.equal(merged?.[0].size, 42);
  assert.equal(merged?.[0].previewUrl, "blob:pending");

  const kept = mergeUserAttachments(
    [{ name: "clip.mp4", path: "D:\\Videos\\a.mp4", size: 99 }],
    [{ name: "clip.mp4", path: "C:\\uploads\\a.mp4", size: 99 }],
  );
  assert.equal(kept?.[0].path, "D:\\Videos\\a.mp4");

  const local: Entry = {
    kind: "user",
    id: "local-2",
    text: "看这个",
    timestamp: Date.now(),
    attachments: [{ name: "clip.mp4", path: "" }],
  };
  const next = applyUserEvent([local], {
    id: "server-3",
    text: "看这个",
    attachments: [{ name: "clip.mp4", path: "C:\\uploads\\a.mp4", size: 9 }],
  });
  const row = next[0];
  assert.equal(row.kind, "user");
  if (row.kind !== "user") return;
  assert.equal(row.attachments?.[0].path, "C:\\uploads\\a.mp4");
  assert.equal(row.attachments?.[0].size, 9);
});

test("user event still dedupes after an immediate send settles the placeholder assistant", () => {
  const local: Entry = {
    kind: "user",
    id: "local-now",
    text: "我在测试cua",
    timestamp: Date.now(),
  };
  const previous = settleAssistant(newAssistant(), "stop");
  const placeholder = settleAssistant(newAssistant(), "interrupted");
  const painted: Entry[] = [local, previous, placeholder];
  const next = applyUserEvent(painted, {
    id: "server-now",
    text: "我在测试cua",
  });
  assert.equal(next.filter((entry) => entry.kind === "user").length, 1);
  const row = next[0];
  assert.equal(row.kind, "user");
  if (row.kind === "user") {
    assert.equal(row.id, "local-now");
    assert.equal(row.serverId, "server-now");
  }
});

test("user event dedupes when thinking already landed on the launch assistant", () => {
  const local: Entry = {
    kind: "user",
    id: "local-think",
    text: "hello",
    timestamp: Date.now(),
  };
  const thinking = appendThinking(newAssistant(), "weighing options");
  const next = applyUserEvent([local, thinking], {
    id: "server-think",
    text: "hello",
  });
  assert.equal(next.filter((entry) => entry.kind === "user").length, 1);
  const row = next[0];
  assert.equal(row.kind, "user");
  if (row.kind === "user") assert.equal(row.serverId, "server-think");
  assert.equal(next.length, 2);
  assert.equal(assistantAt(next, 1).live, true);
});

test("user event still appends a later follow-up that repeats history text", () => {
  const previous: Entry = {
    kind: "user",
    id: "history-user",
    text: "我在测试cua",
    timestamp: 1,
  };
  const live = appendText(newAssistant(), "already replied");
  const next = applyUserEvent([previous, live], {
    id: "server-new",
    text: "我在测试cua",
  });
  assert.equal(next.filter((entry) => entry.kind === "user").length, 2);
});

test("user event does not stamp an old empty turn that happens to share the same text", () => {
  const previous: Entry = {
    kind: "user",
    id: "history-user",
    text: "我在测试cua",
    timestamp: 1,
  };
  const empty = settleAssistant(newAssistant(), "stop");
  const next = applyUserEvent([previous, empty], {
    id: "server-new",
    text: "我在测试cua",
  });
  assert.equal(next.filter((entry) => entry.kind === "user").length, 2);
});

test("task preview message keeps the optimistic user row and ignores a repeat", () => {
  const now = 1_700_000_000_000;
  const local: Entry = {
    kind: "user",
    id: "local-task",
    text: "要求使用cua",
    timestamp: now,
  };
  const painted: Entry[] = [local, newAssistant()];
  const once = applyTaskPreviewMessage(painted, { text: "要求使用cua", now });
  assert.equal(once, painted);
  assert.equal(once.length, 2);
  assert.equal(assistantAt(once, 1).live, true);
  assert.equal(assistantAt(once, 1).stopReason, undefined);

  const repeat = applyTaskPreviewMessage(once, { text: "要求使用cua", now: now + 50 });
  assert.equal(repeat, once);
  assert.equal(repeat.filter((entry) => entry.kind === "user").length, 1);

  const aborted = applyTaskPreviewMessage(
    [local, settleAssistant(newAssistant(), "aborted")],
    { text: "要求使用cua", now: now + 80 },
  );
  assert.equal(aborted.filter((entry) => entry.kind === "user").length, 1);
});

test("task preview message appends when the last user text is different", () => {
  const previous: Entry = {
    kind: "user",
    id: "history-user",
    text: "搜一下",
    timestamp: 1,
  };
  const live = appendText(newAssistant(), "bilibili results");
  const entries: Entry[] = [previous, live];
  const next = applyTaskPreviewMessage(entries, { text: "要求使用cua" });
  assert.equal(next.length, 3);
  const users = next.filter((entry) => entry.kind === "user");
  assert.equal(users.length, 2);
  assert.equal(users[1]?.kind, "user");
  if (users[1]?.kind === "user") assert.equal(users[1].text, "要求使用cua");
  assert.equal(assistantAt(next, 1).live, false);
  assert.equal(assistantAt(next, 1).stopReason, "aborted");
});

test("task preview message still appends a later follow-up that repeats history text", () => {
  const previous: Entry = {
    kind: "user",
    id: "history-user",
    text: "要求使用cua",
    timestamp: 1,
  };
  const live = appendText(newAssistant(), "already replied");
  const next = applyTaskPreviewMessage([previous, live], {
    text: "要求使用cua",
    now: 60_000,
  });
  assert.equal(next.filter((entry) => entry.kind === "user").length, 2);
});

test("live-snapshot hydrates the live assistant and ignores idle snapshots", () => {
  const snapshot: LiveSnapshotEvent = {
    type: "live-snapshot",
    busy: true,
    turn: 3,
    thinking: "weighing options",
    text: "final answer",
    tools: [
      {
        tool_call_id: "t1",
        tool_name: "read",
        args: { path: "a.txt" },
        content: "done",
        is_error: false,
        running: false,
      },
      {
        tool_call_id: "t2",
        tool_name: "bash",
        args: {},
        content: "",
        running: true,
      },
    ],
    approvals: [],
    questions: [],
    plan_reviews: [],
    compaction: false,
  };
  const hydrated = applyLiveSnapshot([], snapshot);
  assert.equal(hydrated.length, 1);
  const assistant = assistantAt(hydrated, 0);
  assert.equal(assistant.live, true);
  assert.equal(assistantText(assistant), "final answer");
  const steps = assistantSteps(assistant);
  assert.equal(steps.filter((step) => step.kind === "thinking").length, 1);
  const thinking = steps.find((step) => step.kind === "thinking");
  assert.equal(thinking?.text, "weighing options");
  assert.equal(thinking?.kind === "thinking" && thinking.running, false);
  const tools = steps.filter((step) => step.kind === "tool");
  assert.equal(tools.length, 2);
  assert.equal(tools[0].id, "t1");
  assert.equal(tools[0].running, false);
  assert.equal(tools[1].id, "t2");
  assert.equal(tools[1].running, true);

  const idle = applyLiveSnapshot(hydrated, {
    ...snapshot,
    busy: false,
    text: "",
    thinking: "",
    tools: [],
  });
  assert.equal(idle, hydrated);
});

test("a busy snapshot with only thinking keeps the live timer running", () => {
  const hydrated = applyLiveSnapshot([], {
    type: "live-snapshot",
    busy: true,
    turn: 1,
    thinking: "still going",
    text: "",
    tools: [],
    approvals: [],
    questions: [],
    plan_reviews: [],
    compaction: false,
  });
  const step = assistantSteps(assistantAt(hydrated, 0))[0];
  assert.equal(step?.kind, "thinking");
  if (step?.kind === "thinking") assert.equal(step.running, true);
});

test("settling a finished turn stops running thinking so the timer cannot keep going", () => {
  let assistant = startThinking(newAssistant());
  assistant = appendThinking(assistant, "halfway");
  const settled = settleAssistant(assistant, "interrupted");
  assert.equal(settled.live, false);
  assert.equal(settled.finalized, true);
  assert.equal(settled.stopReason, "interrupted");
  const step = assistantSteps(settled)[0];
  assert.equal(step?.kind, "thinking");
  if (step?.kind === "thinking") assert.equal(step.running, false);
});

test("a new thinking row closes the previous running thought", () => {
  let assistant = startThinking(newAssistant());
  assistant = appendThinking(assistant, "first");
  assistant = startThinking(assistant);
  assistant = appendThinking(assistant, "second");
  const thoughts = assistantSteps(assistant).filter(
    (step) => step.kind === "thinking",
  );
  assert.equal(thoughts.length, 2);
  if (thoughts[0]?.kind === "thinking") assert.equal(thoughts[0].running, false);
  if (thoughts[1]?.kind === "thinking") assert.equal(thoughts[1].running, true);
});

test("settleLiveAssistants freezes every still-live row", () => {
  const live = appendThinking(startThinking(newAssistant()), "open");
  const settled = { ...newAssistant(), live: false, finalized: true };
  const next = settleLiveAssistants([settled, live], "aborted");
  const closed = assistantAt(next, 1);
  assert.equal(closed.live, false);
  assert.equal(closed.stopReason, "aborted");
  const step = assistantSteps(closed)[0];
  if (step?.kind === "thinking") assert.equal(step.running, false);
});

test("reports from different tasks keep their own citation snapshots and numbering", () => {
  const live = newAssistant();
  const first = applyTaskReportEvent([live], {
    taskId: 17,
    status: "completed",
    report: {
      taskId: 17,
      subAgentId: 1,
      subAgentName: "agent-1",
      task: "one",
      summary: "one",
      status: "completed",
      citations: [
        { index: 1, kind: "web", url: "https://a.test/1" },
        { index: 2, kind: "kb", docId: "doc", pageNo: 2 },
      ],
    },
  });
  const second = applyTaskReportEvent(first, {
    taskId: 24,
    status: "completed",
    report: {
      taskId: 24,
      subAgentId: 2,
      subAgentName: "agent-2",
      task: "two",
      summary: "two",
      status: "completed",
      citations: [
        { index: 1, kind: "web", url: "https://b.test/1" },
        { index: 3, kind: "web", url: "https://b.test/3" },
      ],
    },
  });
  const row = assistantAt(second, 0);
  assert.deepEqual(
    row.taskReports.map((report) => report.taskId),
    [17, 24],
  );
  assert.equal(row.taskReports[0]?.citations?.[0]?.url, "https://a.test/1");
  assert.equal(row.taskReports[1]?.citations?.[1]?.url, "https://b.test/3");
  const scope = buildAnswerCitations({ taskReports: row.taskReports });
  assert.equal(scope.resolveTask(17, 2), 2);
  assert.equal(scope.resolveTask(24, 1), 4);
  assert.equal(scope.resolveTask(24, 3), 3);
  assert.equal(scope.web.length, 3);
  assert.equal(scope.kb.length, 1);
});
