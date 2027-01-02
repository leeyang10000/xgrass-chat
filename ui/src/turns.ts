import {
  addContextUsage,
  hasContextUsage,
  metricsTotalTokens,
} from "./metrics.ts";
import type { ContextUsage } from "./metrics.ts";
import type {
  AppMessageRecord,
  ApprovalAsk,
  AssistantEntry,
  AttachmentRef,
  Entry,
  InjectStep,
  JobView,
  LiveSnapshotEvent,
  PlanCard,
  PresentedFile,
  ProcessBlock,
  QuestionAnswer,
  QuestionAsk,
  Step,
  TaskCard,
  TaskReportCard,
  ToolStep,
  TodoItem,
  TurnBlock,
  UserEntry,
  WorkspaceChangesSummary,
} from "./types.ts";
import { mergePresentedFiles, stampPresentedTaskId } from "./present.ts";
import { isTerminalTaskStatus } from "./lib/taskStatus.ts";
import { mergeAppMessages } from "./apps.ts";

let count = 0;

/** A process-local unique id for a rendered row or turn. */
export function uid(prefix: string): string {
  count += 1;
  return `${prefix}-${Date.now().toString(36)}-${count}`;
}

export function newAssistant(startedAt = Date.now()): AssistantEntry {
  return {
    kind: "assistant",
    id: uid("assistant"),
    blocks: [],
    cards: [],
    planCards: [],
    taskCards: [],
    taskReports: [],
    presented: [],
    workspaceChanges: [],
    citations: [],
    live: true,
    startedAt,
    finalized: false,
    turnCount: 0,
  };
}

/**
 * Keep the newest plan file card. A revised `exit_plan_mode` replaces the card
 * from the previous round instead of stacking two plans.
 */
export function addPlanCard(assistant: AssistantEntry, card: PlanCard): AssistantEntry {
  const last = assistant.planCards[assistant.planCards.length - 1];
  if (last?.id === card.id) return assistant;
  return { ...assistant, planCards: [card] };
}

/** Add or refresh one dispatched task card on the assistant turn. */
export function addTaskCard(assistant: AssistantEntry, card: TaskCard): AssistantEntry {
  const index = assistant.taskCards.findIndex((value) => value.taskId === card.taskId);
  if (index === -1) return { ...assistant, taskCards: [...assistant.taskCards, card] };
  const taskCards = [...assistant.taskCards];
  taskCards[index] = { ...taskCards[index], ...card };
  return { ...assistant, taskCards };
}

/** Apply a live status/summary update to one task card. */
export function updateTaskCard(
  assistant: AssistantEntry,
  taskId: number,
  patch: Partial<TaskCard>,
): AssistantEntry {
  const index = assistant.taskCards.findIndex((value) => value.taskId === taskId);
  if (index === -1) return assistant;
  const current = assistant.taskCards[index];
  const { status: patchStatus, ...rest } = patch;
  // A settled card stays settled: late worker events may still refresh its
  // capability badges, but must not flip it back to working/waiting_user.
  const status =
    patchStatus !== undefined && !isTerminalTaskStatus(current.status)
      ? patchStatus
      : current.status;
  if (Object.keys(rest).length === 0 && status === current.status) {
    return assistant;
  }
  const taskCards = [...assistant.taskCards];
  taskCards[index] = { ...current, ...rest, status };
  return { ...assistant, taskCards };
}

/** Drop one pending approval overlay when its request is dismissed. */
export function dismissApproval(queue: ApprovalAsk[], requestId: string): ApprovalAsk[] {
  if (!queue.some((item) => item.requestId === requestId)) return queue;
  return queue.filter((item) => item.requestId !== requestId);
}

/**
 * A settled worker completion with no lead reply yet. Continue-mode reports
 * land here until `turn-start` absorbs them into the short-answer round.
 */
export function isReportOnlyAssistant(assistant: AssistantEntry): boolean {
  return (
    assistant.taskReports.length > 0 &&
    assistantText(assistant).length === 0 &&
    assistantSteps(assistant).length === 0 &&
    assistant.taskCards.length === 0 &&
    assistant.planCards.length === 0 &&
    assistant.cards.length === 0 &&
    (assistant.appMessages?.length ?? 0) === 0 &&
    !assistant.workerSummary
  );
}

/**
 * Hide a dispatch card once this turn already shows the matching completion
 * card, so wait mode does not paint two rows for the same task.
 */
export function visibleTaskCards(assistant: AssistantEntry): TaskCard[] {
  if (assistant.taskReports.length === 0) return assistant.taskCards;
  return assistant.taskCards.filter(
    (card) =>
      !assistant.taskReports.some((report) => report.taskId === card.taskId),
  );
}

/** Attach one completed worker report (and its files) onto an existing turn. */
export function attachTaskReport(
  assistant: AssistantEntry,
  report: TaskReportCard | null | undefined,
  files: PresentedFile[] = [],
  changes?: WorkspaceChangesSummary | null,
): AssistantEntry {
  let next = assistant;
  if (report) next = addTaskReport(next, report);
  next = addPresentedFiles(next, files);
  return addWorkspaceChanges(next, changes);
}

/**
 * Fold a trailing card-only completion into the lead's next turn instead of
 * opening a second round underneath it.
 */
export function absorbTrailingReportOnly(
  entries: Entry[],
  mutate: (assistant: AssistantEntry) => AssistantEntry,
): Entry[] {
  const last = entries[entries.length - 1];
  if (last?.kind === "assistant" && !last.live && isReportOnlyAssistant(last)) {
    const next = [...entries];
    next[next.length - 1] = mutate({
      ...last,
      live: true,
      finalized: false,
      durationMs: 0,
      metrics: undefined,
    });
    return next;
  }
  return withLiveAssistant(entries, mutate);
}

/**
 * Live worker completion: attach to the current lead turn when one is open
 * (wait mode), otherwise keep a card-only row for the next `turn-start`.
 */
export function applyTaskReportEvent(
  entries: Entry[],
  args: {
    taskId: number;
    status: string;
    report?: TaskReportCard | null;
    files?: PresentedFile[];
    changes?: WorkspaceChangesSummary | null;
    summary?: string;
  },
): Entry[] {
  const cleaned = dropEmptyLiveAssistants(entries);
  const withStatus = cleaned.map((entry) => {
    if (entry.kind !== "assistant") return entry;
    return updateTaskCard(entry, args.taskId, { status: args.status });
  });
  const files = stampPresentedTaskId(args.files ?? [], args.taskId);
  const live = liveAssistantIndex(withStatus);
  if (live !== -1) {
    const next = [...withStatus];
    next[live] = attachTaskReport(
      next[live] as AssistantEntry,
      args.report,
      files,
      args.changes,
    );
    return next;
  }
  const last = withStatus[withStatus.length - 1];
  if (last?.kind === "assistant" && isReportOnlyAssistant(last)) {
    const next = [...withStatus];
    next[next.length - 1] = attachTaskReport(last, args.report, files, args.changes);
    return next;
  }
  let entry: AssistantEntry = {
    ...newAssistant(),
    live: false,
    finalized: true,
    stopReason: "stop",
  };
  if (args.report) {
    entry = attachTaskReport(entry, args.report, files, args.changes);
  } else if (args.summary) {
    entry = {
      ...addPresentedFiles(entry, files),
      blocks: [{ kind: "text", id: uid("text"), text: args.summary }],
    };
    entry = addWorkspaceChanges(entry, args.changes);
  }
  return [...withStatus, entry];
}

/** Append one completed worker report card without touching the dispatch cards. */
export function addTaskReport(
  assistant: AssistantEntry,
  report: TaskReportCard,
): AssistantEntry {
  const index = assistant.taskReports.findIndex(
    (value) => value.taskId === report.taskId,
  );
  if (index === -1) {
    return { ...assistant, taskReports: [...assistant.taskReports, report] };
  }
  const taskReports = [...assistant.taskReports];
  taskReports[index] = report;
  return { ...assistant, taskReports };
}

/** Attach one merged or per-turn changed-files summary to an assistant row. */
export function addWorkspaceChanges(
  assistant: AssistantEntry,
  changes: WorkspaceChangesSummary | null | undefined,
): AssistantEntry {
  if (!changes || !Array.isArray(changes.files) || changes.files.length === 0) {
    return assistant;
  }
  const current = assistant.workspaceChanges ?? [];
  const duplicate = current.some(
    (entry) =>
      entry.turn === changes.turn &&
      entry.cwd === changes.cwd &&
      entry.added === changes.added &&
      entry.deleted === changes.deleted &&
      entry.total === changes.total &&
      entry.files.length === changes.files.length &&
      entry.files.every(
        (file, index) =>
          file.path === changes.files[index]?.path &&
          file.added === changes.files[index]?.added &&
          file.deleted === changes.files[index]?.deleted,
      ),
  );
  if (duplicate) return assistant;
  return { ...assistant, workspaceChanges: [...current, changes] };
}

/** Attach app message records to this assistant row, deduping repeated events. */
export function addAppMessages(
  assistant: AssistantEntry,
  records: readonly AppMessageRecord[],
): AssistantEntry {
  if (records.length === 0) return assistant;
  const merged = mergeAppMessages(assistant.appMessages, records);
  if (merged.length === (assistant.appMessages?.length ?? 0)) return assistant;
  return { ...assistant, appMessages: merged };
}

/** One live `app-message` event lands on the current assistant row once. */
export function addAppMessage(
  assistant: AssistantEntry,
  record: AppMessageRecord,
): AssistantEntry {
  return addAppMessages(assistant, [record]);
}

/**
 * Attach one live `app-message` event to the newest assistant row, creating a
 * settled card-only row when the event arrives without an assistant turn.
 */
export function addAppMessageEntry(
  entries: Entry[],
  record: AppMessageRecord,
): Entry[] {
  const live = liveAssistantIndex(entries);
  const index = live !== -1 ? live : latestAssistantIndex(entries);
  if (index === -1) {
    const assistant = addAppMessage(newAssistant(record.timestamp), record);
    return [
      ...entries,
      { ...assistant, live: false, finalized: true, stopReason: "stop" },
    ];
  }
  const next = [...entries];
  next[index] = addAppMessage(next[index] as AssistantEntry, record);
  return next;
}

/** Register files declared by `present` on the turn that owns the tool call. */
export function addPresentedFiles(
  assistant: AssistantEntry,
  files: PresentedFile[],
): AssistantEntry {
  if (files.length === 0) return assistant;
  const presented = mergePresentedFiles(assistant.presented, files);
  return presented === assistant.presented ? assistant : { ...assistant, presented };
}

/** The process steps of every group, in transcript order. */
export function assistantSteps(assistant: AssistantEntry): Step[] {
  return assistant.blocks.flatMap((block) =>
    block.kind === "process" ? block.steps : [],
  );
}

/** The reply text of every text block, joined the way the copy action expects. */
export function assistantText(assistant: AssistantEntry): string {
  let text = "";
  for (const block of assistant.blocks) {
    if (block.kind !== "text") continue;
    const part = block.text.trim();
    if (!part) continue;
    text = text ? `${text}\n\n${part}` : part;
  }
  return text;
}

/** True when the row carries no visible reply, process step, card or artifact. */
export function isEmptyAssistant(assistant: AssistantEntry): boolean {
  return assistantHasNoOutput(assistant) && assistantSteps(assistant).length === 0;
}

function assistantHasNoOutput(assistant: AssistantEntry): boolean {
  return (
    assistantText(assistant).length === 0 &&
    assistant.cards.length === 0 &&
    assistant.planCards.length === 0 &&
    assistant.taskCards.length === 0 &&
    assistant.taskReports.length === 0 &&
    assistant.presented.length === 0 &&
    (assistant.workspaceChanges?.length ?? 0) === 0 &&
    (assistant.appMessages?.length ?? 0) === 0 &&
    !assistant.workerSummary &&
    assistant.citations.length === 0 &&
    !assistant.error
  );
}

/**
 * Trailing chrome after an optimistic user row: an empty placeholder, or a
 * thinking-only row that received deltas before the matching `user` event.
 * Live vs settled does not matter — an immediate send often interrupts that
 * placeholder before the server id arrives.
 */
function isOptimisticUserSkipAssistant(entry: Entry): boolean {
  if (entry.kind !== "assistant") return false;
  if (isEmptyAssistant(entry)) return true;
  if (!assistantHasNoOutput(entry)) return false;
  const steps = assistantSteps(entry);
  return steps.length > 0 && steps.every((step) => step.kind === "thinking");
}

/** A new process group opens after a reply (or at the start of the turn). */
function ensureProcess(blocks: TurnBlock[]): TurnBlock[] {
  const last = blocks[blocks.length - 1];
  if (last?.kind === "process") return blocks;
  return [...blocks, { kind: "process", id: uid("process"), steps: [] }];
}

/** Mutate the current (last) process group, opening one when needed. */
function withProcess(
  assistant: AssistantEntry,
  mutate: (steps: Step[]) => Step[],
): AssistantEntry {
  const blocks = ensureProcess(assistant.blocks);
  const index = blocks.length - 1;
  const block = blocks[index] as ProcessBlock;
  const steps = mutate(block.steps);
  if (steps === block.steps) {
    return blocks === assistant.blocks ? assistant : { ...assistant, blocks };
  }
  const next = [...blocks];
  next[index] = { ...block, steps };
  return { ...assistant, blocks: next };
}

/** A new assistant message starts: never append its text to the previous reply. */
export function startTurn(assistant: AssistantEntry): AssistantEntry {
  const turnCount = (assistant.turnCount || 0) + 1;
  const last = assistant.blocks[assistant.blocks.length - 1];
  const blocks =
    last?.kind === "text" && last.text.trim()
      ? [...assistant.blocks, { kind: "text", id: uid("text"), text: "" } satisfies TurnBlock]
      : assistant.blocks;
  return { ...assistant, turnCount, blocks };
}

/** Open a thinking row in the current process group. */
export function startThinking(assistant: AssistantEntry): AssistantEntry {
  return withProcess(finishThinking(assistant), (steps) => [
    ...steps,
    { kind: "thinking", id: uid("thinking"), text: "", running: true },
  ]);
}

/** Append a reasoning delta to the current running thinking row. */
export function appendThinking(
  assistant: AssistantEntry,
  delta: string,
): AssistantEntry {
  return withProcess(assistant, (steps) => {
    for (let index = steps.length - 1; index >= 0; index -= 1) {
      const step = steps[index];
      if (step.kind === "thinking" && step.running) {
        const next = [...steps];
        next[index] = { ...step, text: step.text + delta };
        return next;
      }
    }
    return [
      ...steps,
      { kind: "thinking", id: uid("thinking"), text: delta, running: true },
    ];
  });
}

/** Close the newest running thinking row; empty ones are dropped. */
export function finishThinking(assistant: AssistantEntry): AssistantEntry {
  let found = false;
  const blocks = [...assistant.blocks];
  for (let blockIndex = blocks.length - 1; blockIndex >= 0 && !found; blockIndex -= 1) {
    const block = blocks[blockIndex];
    if (block.kind !== "process") continue;
    const steps = [...block.steps];
    for (let index = steps.length - 1; index >= 0; index -= 1) {
      const step = steps[index];
      if (step.kind !== "thinking" || !step.running) continue;
      if (!step.text.trim()) steps.splice(index, 1);
      else steps[index] = { ...step, running: false };
      blocks[blockIndex] = { ...block, steps };
      found = true;
      break;
    }
  }
  return found ? { ...assistant, blocks } : assistant;
}

/** Mark every in-flight thinking/tool row settled so a finished turn cannot keep timing. */
export function closeRunningSteps(assistant: AssistantEntry): AssistantEntry {
  let changed = false;
  const blocks = assistant.blocks.map((block) => {
    if (block.kind !== "process") return block;
    let blockChanged = false;
    const steps: typeof block.steps = [];
    for (const step of block.steps) {
      if (step.kind === "thinking" && step.running) {
        blockChanged = true;
        if (step.text.trim()) steps.push({ ...step, running: false });
        continue;
      }
      if (step.kind === "tool" && step.running) {
        blockChanged = true;
        steps.push({ ...step, running: false });
        continue;
      }
      steps.push(step);
    }
    if (!blockChanged) return block;
    changed = true;
    return { ...block, steps };
  });
  return changed ? { ...assistant, blocks } : assistant;
}

/** Freeze a live assistant: duration, stop reason, and any still-running steps. */
export function settleAssistant(
  assistant: AssistantEntry,
  stopReason: string,
  durationMs?: number,
): AssistantEntry {
  const closed = closeRunningSteps(assistant);
  const reason =
    assistant.stopReason === "aborted" || assistant.stopReason === "interrupted"
      ? assistant.stopReason
      : stopReason;
  return {
    ...closed,
    live: false,
    finalized: true,
    durationMs:
      durationMs ?? closed.durationMs ?? Math.max(1, Date.now() - closed.startedAt),
    stopReason: reason,
  };
}

/** Settle every still-live assistant row (stop, idle snapshot, a new send). */
export function settleLiveAssistants(
  entries: Entry[],
  stopReason = "interrupted",
): Entry[] {
  let changed = false;
  const next = entries.map((entry) => {
    if (entry.kind !== "assistant" || !entry.live || entry.finalized) {
      return entry;
    }
    changed = true;
    return settleAssistant(entry, stopReason);
  });
  return changed ? next : entries;
}

/** Add a context injection row to the current process group. */
export function pushInject(assistant: AssistantEntry, step: InjectStep): AssistantEntry {
  return withProcess(assistant, (steps) => [...steps, step]);
}

/**
 * One settled background job as a normal process tool row. The job kind picks
 * the terminal body (`bash` / `pwsh` …); the label is the row title and the
 * inline output is the expandable content.
 */
export function jobToolStep(job: JobView): ToolStep {
  const status = job.status || "";
  const label = (job.label || "").trim();
  return {
    kind: "tool",
    id: job.jobId,
    name: job.kind || "job",
    title: label || job.jobId,
    args: {},
    content: job.output ?? "",
    isError: status === "failed" || status === "killed",
    running: false,
  };
}

/** Append a tool row to the current process group unless it is already there. */
export function startTool(assistant: AssistantEntry, tool: ToolStep): AssistantEntry {
  if (
    assistantSteps(assistant).some(
      (step) => step.kind === "tool" && step.id === tool.id,
    )
  ) {
    return assistant;
  }
  return withProcess(assistant, (steps) => [...steps, tool]);
}

/** Update one tool row wherever its process group lives. */
export function updateTool(
  assistant: AssistantEntry,
  id: string,
  mutate: (tool: ToolStep) => ToolStep,
): AssistantEntry {
  let changed = false;
  const blocks = assistant.blocks.map((block) => {
    if (block.kind !== "process") return block;
    let blockChanged = false;
    const steps = block.steps.map((step) => {
      if (step.kind !== "tool" || step.id !== id) return step;
      const next = mutate(step);
      if (next !== step) blockChanged = true;
      return next;
    });
    if (!blockChanged) return block;
    changed = true;
    return { ...block, steps };
  });
  return changed ? { ...assistant, blocks } : assistant;
}

/** Mutate the last tool step matching `predicate`, scanning blocks backwards. */
function updateLastToolStep(
  assistant: AssistantEntry,
  predicate: (step: ToolStep) => boolean,
  mutate: (step: ToolStep) => ToolStep,
): AssistantEntry {
  const blocks = [...assistant.blocks];
  for (let blockIndex = blocks.length - 1; blockIndex >= 0; blockIndex -= 1) {
    const block = blocks[blockIndex];
    if (block.kind !== "process") continue;
    for (let index = block.steps.length - 1; index >= 0; index -= 1) {
      const step = block.steps[index];
      if (step.kind !== "tool" || !predicate(step)) continue;
      const next = mutate(step);
      if (next === step) return assistant;
      const steps = [...block.steps];
      steps[index] = next;
      blocks[blockIndex] = { ...block, steps };
      return { ...assistant, blocks };
    }
  }
  return assistant;
}

/** Fold the authoritative full checklist into the live `todo_write` card. */
export function applyTodo(assistant: AssistantEntry, todos: TodoItem[]): AssistantEntry {
  return updateLastToolStep(
    assistant,
    (step) => step.name === "todo_write",
    (step) => ({ ...step, todos }),
  );
}

/**
 * Bind a pending `question-ask` to the `ask_user_question` row that is
 * currently blocked on it, so the settled Q&A lands in that process step.
 * The live card itself is the composer overlay.
 */
export function bindQuestionAsk(
  assistant: AssistantEntry,
  ask: QuestionAsk,
): AssistantEntry {
  return updateLastToolStep(
    assistant,
    (step) => step.name === "ask_user_question" && step.running,
    (step) => ({ ...step, ask }),
  );
}

/**
 * Settle the process row the moment the composer overlay is answered or
 * cancelled, so the Q&A shows immediately instead of flashing the raw args
 * until `tool-end`. A cancelled card keeps the same text the backend stores,
 * which the settled renderer already reads as skipped.
 */
export function settleQuestionAsk(
  assistant: AssistantEntry,
  answers: QuestionAnswer[] | null,
): AssistantEntry {
  return updateLastToolStep(
    assistant,
    (step) => step.name === "ask_user_question" && step.running,
    (step) => ({
      ...step,
      running: false,
      ask: undefined,
      isError: answers === null,
      content:
        answers === null ? "question was cancelled" : JSON.stringify({ answers }),
    }),
  );
}

/** Attach or update one delegated child's live activity. */
export function applySubagent(
  assistant: AssistantEntry,
  agent: Record<string, unknown>,
): AssistantEntry {
  const name = typeof agent.name === "string" ? agent.name : "";
  if (!name) return assistant;
  const event = typeof agent.event === "string" ? agent.event : "";
  const status = typeof agent.status === "string" ? agent.status : "running";
  const childId = typeof agent.childId === "string" ? agent.childId : undefined;
  if (!event) {
    // The spawn descriptor names the child; bind it to the delegation card.
    return updateLastToolStep(
      assistant,
      (step) =>
        (step.name === "subagent" ||
          step.name === "subagent_fork" ||
          step.name === "dispatch_task" ||
          step.name === "send_subagent") &&
        step.subagent === undefined,
      (step) => ({
        ...step,
        subagent: { name, childId, status, text: "", tools: [] },
      }),
    );
  }
  return updateLastToolStep(
    assistant,
    (step) => step.subagent?.name === name,
    (step) => {
      const trace = step.subagent;
      if (!trace) return step;
      // The dispatch row only tracks coarse status. Worker text, reasoning and
      // tool activity stay in TaskPreview (which subscribes to `subagent`
      // itself) instead of folding into the main transcript.
      const reason =
        event === "turn-end" && typeof agent.reason === "string"
          ? agent.reason
          : trace.reason;
      return {
        ...step,
        subagent: {
          name,
          childId: trace.childId ?? childId,
          status,
          text: trace.text,
          tools: trace.tools,
          reason,
        },
      };
    },
  );
}

/** Mark a delegated child inactive when its settlement notice arrives. */
export function settleSubagent(
  assistant: AssistantEntry,
  agent: Record<string, unknown>,
): AssistantEntry {
  const name = typeof agent.name === "string" ? agent.name : "";
  if (!name) return assistant;
  return updateLastToolStep(
    assistant,
    (step) => step.subagent?.name === name,
    (step) => {
      const trace = step.subagent;
      if (!trace) return step;
      const closing =
        typeof agent.closingMessage === "string" ? agent.closingMessage : "";
      return {
        ...step,
        subagent: {
          ...trace,
          status: "inactive",
          reason:
            typeof agent.stopReason === "string" ? agent.stopReason : trace.reason,
          text: trace.text || closing,
        },
      };
    },
  );
}

/** Append a text delta to the current reply; a process group closes first. */
export function appendText(assistant: AssistantEntry, delta: string): AssistantEntry {
  const blocks = assistant.blocks;
  const last = blocks[blocks.length - 1];
  if (last?.kind === "text") {
    const next = [...blocks];
    next[next.length - 1] = { ...last, text: last.text + delta };
    return { ...assistant, blocks: next };
  }
  return {
    ...assistant,
    blocks: [...blocks, { kind: "text", id: uid("text"), text: delta }],
  };
}

export function liveAssistantIndex(entries: Entry[]): number {
  for (let index = entries.length - 1; index >= 0; index -= 1) {
    const entry = entries[index];
    if (entry.kind === "assistant" && entry.live && !entry.finalized) return index;
  }
  return -1;
}

/**
 * Remove empty live rows left behind by late stream events. Settled rows stay
 * even when empty so an explicit interruption or error is still visible.
 */
export function dropEmptyLiveAssistants(entries: Entry[]): Entry[] {
  let changed = false;
  const next = entries.filter((entry) => {
    const emptyLive =
      entry.kind === "assistant" &&
      entry.live &&
      !entry.finalized &&
      isEmptyAssistant(entry);
    if (emptyLive) changed = true;
    return !emptyLive;
  });
  return changed ? next : entries;
}

/** The newest assistant row, whether it is still streaming or already settled. */
export function latestAssistantIndex(entries: Entry[]): number {
  for (let index = entries.length - 1; index >= 0; index -= 1) {
    if (entries[index].kind === "assistant") return index;
  }
  return -1;
}

/**
 * Reopen a settled (or crash-orphaned) assistant as the live turn.
 *
 * History marks an open `turn/start` as `stopReason: interrupted` so a reload
 * of a dead session looks paused, not completed. A still-running task then
 * hydrates that row as live; the interrupted label must not follow it.
 */
export function reopenLiveAssistant(assistant: AssistantEntry): AssistantEntry {
  if (assistant.live && !assistant.finalized && assistant.stopReason == null) {
    return assistant;
  }
  return {
    ...assistant,
    live: true,
    finalized: false,
    stopReason: undefined,
  };
}

/**
 * Overlay live events continue the newest assistant even after it settled.
 * Unlike `withLiveAssistant` this never opens a second turn's chrome; if the
 * preview has no assistant yet, one is created.
 */
export function continueLatestAssistant(
  entries: Entry[],
  mutate: (assistant: AssistantEntry) => AssistantEntry,
): Entry[] {
  const live = liveAssistantIndex(entries);
  const index = live !== -1 ? live : latestAssistantIndex(entries);
  // A user row below the newest assistant means a new round is starting (a
  // steering send): open a fresh assistant under it instead of reviving the
  // settled one above it.
  const trailing = entries[entries.length - 1];
  if (trailing?.kind === "user") {
    return [...entries, mutate(newAssistant(trailing.timestamp))];
  }
  if (index === -1) return [...entries, mutate(newAssistant())];
  const next = [...entries];
  next[index] = mutate(reopenLiveAssistant(next[index] as AssistantEntry));
  return next;
}

/**
 * Force a new process group even when the previous round had no text reply.
 * The lead transcript and task overlay use `startTurn` instead, so finished
 * tools stay inside the live "正在思考" group until a real reply lands.
 */
export function startContinuedTurn(assistant: AssistantEntry): AssistantEntry {
  const started = startTurn(assistant);
  const last = started.blocks[started.blocks.length - 1];
  if (last?.kind !== "process") return started;
  return {
    ...started,
    blocks: [
      ...started.blocks,
      { kind: "text", id: uid("text"), text: "" } satisfies TurnBlock,
    ],
  };
}

/** True when a new user round already started below the live assistant row. */
export function userAfterLive(entries: Entry[], liveIndex: number): boolean {
  return entries.slice(liveIndex + 1).some((entry) => entry.kind === "user");
}

export function withLiveAssistant(
  entries: Entry[],
  mutate: (assistant: AssistantEntry) => AssistantEntry,
  create = true,
): Entry[] {
  const index = liveAssistantIndex(entries);
  if (index === -1) {
    if (!create) return entries;
    return [...entries, mutate(newAssistant())];
  }
  if (userAfterLive(entries, index)) {
    // A new round is already queued below the old live row: settle it and open
    // a fresh assistant under the trailing user so its events never land above.
    const settled = settleLiveAssistants(entries, "interrupted");
    const trailing = settled[settled.length - 1];
    const startedAt = trailing?.kind === "user" ? trailing.timestamp : undefined;
    return [...settled, mutate(newAssistant(startedAt))];
  }
  const next = [...entries];
  next[index] = mutate(next[index] as AssistantEntry);
  return next;
}

/**
 * Usage notes can arrive after `done` finalized the row, so `context` must
 * land on the newest assistant even when no live turn is left. Prefer the live
 * turn while one exists; otherwise mutate the last settled assistant. Unlike
 * `withLiveAssistant` this never opens a fresh turn for a late note.
 */
export function withLatestAssistant(
  entries: Entry[],
  mutate: (assistant: AssistantEntry) => AssistantEntry,
): Entry[] {
  const live = liveAssistantIndex(entries);
  const index = live !== -1 ? live : latestAssistantIndex(entries);
  if (index === -1) return entries;
  const next = [...entries];
  next[index] = mutate(next[index] as AssistantEntry);
  return next;
}

/** A row with real tokens is already accounted for (timing alone is not). */
function hasTokenTotal(assistant: AssistantEntry): boolean {
  if (!assistant.metrics) return false;
  return metricsTotalTokens(assistant.metrics) > 0;
}

/**
 * Fold a `context` usage note into one assistant. Live turns always
 * accumulate (one LLM call per note). A settled row that already has a token
 * total skips, so a `done` fallback and a late `context` cannot double-count
 * the same totals. A settled row with only timing still accepts late tokens.
 */
export function applyContextUsage(
  assistant: AssistantEntry,
  event: ContextUsage,
): AssistantEntry {
  if (!assistant.live && hasTokenTotal(assistant)) return assistant;
  return {
    ...assistant,
    metrics: addContextUsage(assistant.metrics, event),
  };
}

/**
 * `done` is a run-level fallback for the per-call `context` notes. The local
 * ledger already populated the row, so a row with a token total skips it to
 * avoid double-counting. A `done` with no usage fields at all (for example the
 * error path) leaves the notes untouched instead of stamping an empty chip.
 * An all-zero `done` adds zero to the existing buckets, so local numbers are
 * never wiped. Provider/model may still be copied onto metrics that already
 * exist.
 */
export function applyDoneUsage(
  assistant: AssistantEntry,
  event: ContextUsage,
): AssistantEntry {
  if (hasTokenTotal(assistant)) return assistant;
  if (!hasContextUsage(event) && !assistant.metrics) return assistant;
  return { ...assistant, metrics: addContextUsage(assistant.metrics, event) };
}

/** Prefer the persisted path/size from the server without dropping a live preview URL. */
export function mergeUserAttachments(
  optimistic: AttachmentRef[] | undefined,
  server: AttachmentRef[] | undefined,
): AttachmentRef[] | undefined {
  if (server && server.length > 0) {
    if (!optimistic || optimistic.length === 0) return server;
    return optimistic.map((item, index) => {
      const next = server[index];
      if (!next) return item;
      return {
        ...item,
        name: next.name || item.name,
        path: item.path || next.path,
        size: item.size || next.size,
      };
    });
  }
  return optimistic;
}

const USER_EVENT_MATCH_MS = 15_000;

/**
 * Fold a broadcast `user` event into the transcript. A sender that already
 * painted the optimistic row gets the server id stamped instead of a second
 * bubble; every other client appends the row.
 */
export function applyUserEvent(
  entries: Entry[],
  event: { id: string; text: string; attachments?: AttachmentRef[]; plan?: boolean },
): Entry[] {
  if (
    entries.some(
      (entry) => entry.kind === "user" && entry.serverId === event.id,
    )
  ) {
    return entries;
  }
  // The sender's optimistic row may be followed by the empty (or thinking-only)
  // assistant that `launch()` opens immediately. An immediate send often
  // settles that row before the `user` event, so skip placeholders whether or
  // not they are still live — same rule as `applyTaskPreviewMessage`.
  let index = entries.length - 1;
  while (index >= 0) {
    if (isOptimisticUserSkipAssistant(entries[index])) {
      index -= 1;
      continue;
    }
    break;
  }
  const candidate = index >= 0 ? entries[index] : undefined;
  const now = Date.now();
  if (
    candidate?.kind === "user" &&
    !candidate.serverId &&
    candidate.text === event.text &&
    now - candidate.timestamp < USER_EVENT_MATCH_MS
  ) {
    const next = [...entries];
    next[index] = {
      ...candidate,
      serverId: event.id,
      attachments: mergeUserAttachments(candidate.attachments, event.attachments),
      plan: candidate.plan || event.plan || undefined,
    };
    return next;
  }
  const entry: UserEntry = {
    kind: "user",
    id: event.id,
    serverId: event.id,
    text: event.text,
    timestamp: now,
    attachments:
      event.attachments && event.attachments.length > 0
        ? event.attachments
        : undefined,
    plan: event.plan || undefined,
  };
  return [...settleLiveAssistants(entries, "interrupted"), entry];
}

const TASK_PREVIEW_MESSAGE_MATCH_MS = USER_EVENT_MATCH_MS;

/**
 * Fold a worker `message` event into the task overlay. The sender already
 * painted the optimistic row (plus an empty live assistant); a matching last
 * user bubble is kept, including a repeated delivery of the same text. A
 * message that is not on screen yet aborts the live round and appends a row.
 */
export function applyTaskPreviewMessage(
  entries: Entry[],
  event: { text: string; attachments?: AttachmentRef[]; now?: number },
): Entry[] {
  const text = event.text ?? "";
  const attachments =
    event.attachments && event.attachments.length > 0
      ? event.attachments
      : undefined;
  if (!text && !attachments) return entries;
  const now = event.now ?? Date.now();
  let index = entries.length - 1;
  while (index >= 0) {
    const candidate = entries[index];
    // Skip the empty or thinking-only assistant that send paints after the
    // optimistic user row so a repeat event does not add a second bubble.
    if (isOptimisticUserSkipAssistant(candidate)) {
      index -= 1;
      continue;
    }
    break;
  }
  const candidate = index >= 0 ? entries[index] : undefined;
  if (
    candidate?.kind === "user" &&
    candidate.text === text &&
    now - candidate.timestamp < TASK_PREVIEW_MESSAGE_MATCH_MS
  ) {
    if (!attachments) return entries;
    const next = [...entries];
    next[index] = {
      ...candidate,
      attachments: mergeUserAttachments(candidate.attachments, attachments),
    };
    return next;
  }
  const settled = withLatestAssistant(entries, (assistant) =>
    assistant.live ? settleAssistant(assistant, "aborted") : assistant,
  );
  return [
    ...settled,
    {
      kind: "user",
      id: uid("user"),
      text,
      timestamp: now,
      attachments,
    },
  ];
}

/**
 * Hydrate the live turn from the first SSE `live-snapshot` frame. A busy
 * snapshot replaces (or opens) the live assistant and fills thinking, running
 * tools and answer text; an idle snapshot leaves the transcript untouched.
 */
export function applyLiveSnapshot(
  entries: Entry[],
  snapshot: LiveSnapshotEvent,
): Entry[] {
  if (!snapshot.busy) return entries;
  const liveIndex = liveAssistantIndex(entries);
  const stale =
    liveIndex !== -1 && userAfterLive(entries, liveIndex);
  const baseEntries =
    stale && liveIndex !== -1
      ? settleLiveAssistants(entries, "interrupted")
      : entries;
  const existingIndex =
    liveIndex === -1 || stale ? -1 : liveIndex;
  const existing =
    existingIndex !== -1 ? (baseEntries[existingIndex] as AssistantEntry) : null;
  const trailingUser = stale
    ? [...baseEntries].reverse().find((entry) => entry.kind === "user")
    : undefined;
  const startedAt =
    existing?.startedAt ??
    (trailingUser?.kind === "user" ? trailingUser.timestamp : Date.now());
  const blank = newAssistant(startedAt);
  let hydrated: AssistantEntry = existing
    ? { ...blank, id: existing.id, startedAt: existing.startedAt }
    : blank;
  if (snapshot.thinking) {
    hydrated = startThinking(hydrated);
    hydrated = appendThinking(hydrated, snapshot.thinking);
  }
  const hasFollowOn =
    (snapshot.tools?.length ?? 0) > 0 || Boolean(snapshot.text);
  if (hasFollowOn) hydrated = finishThinking(hydrated);
  for (const tool of snapshot.tools ?? []) {
    hydrated = startTool(hydrated, {
      kind: "tool",
      id: tool.tool_call_id,
      name: tool.tool_name,
      args:
        tool.args && typeof tool.args === "object" && !Array.isArray(tool.args)
          ? tool.args
          : {},
      content: tool.content ?? "",
      isError: Boolean(tool.is_error),
      running: tool.running !== false,
      details: tool.details ?? null,
    });
  }
  if (snapshot.text) hydrated = appendText(hydrated, snapshot.text);
  if (existingIndex === -1) return [...baseEntries, hydrated];
  const next = [...baseEntries];
  next[existingIndex] = hydrated;
  return next;
}
