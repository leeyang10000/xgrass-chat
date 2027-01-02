import type {
  AppMessageRecord,
  AssistantEntry,
  AssistantMetrics,
  Citation,
  Entry,
  HistoryItem,
  HistoryPayload,
  HistoryTool,
  PlanCard,
  PresentedFile,
  ProcessBlock,
  ProcessCountBuckets,
  ScheduleRecord,
  SessionStats,
  Step,
  SubagentTrace,
  TaskCard,
  TaskReportCard,
  TextBlock,
  TodoItem,
  TurnBlock,
  WorkerSummary,
  WorkspaceChangedFile,
  WorkspaceChangesSummary,
  WorkspaceFileDiff,
} from "./types";
import { citationsFromDetails, mergeCitations } from "./citations.ts";
import { planCardFromTool } from "./plan.ts";
import {
  mergePresentedFiles,
  presentedFilesFrom,
  presentedFromTool,
  stampPresentedTaskId,
} from "./present.ts";
import { normalizeCompactRows } from "./lib/compactJob.ts";
import { isReportOnlyAssistant, jobToolStep, startTool } from "./turns.ts";
import { normalizeSessionStats } from "./session-stats.ts";
import { mergeAppMessages, normalizeAppMessages } from "./apps.ts";

type AssistantItem = Extract<HistoryItem, { role: "assistant" }> & {
  interrupted?: boolean;
};

function historyStopReason(item: AssistantItem): string {
  if (
    item.stopReason === "aborted" ||
    item.stopReason === "interrupted" ||
    item.stopReason === "error"
  ) {
    return item.stopReason;
  }
  if (item.interrupted) return "aborted";
  return item.stopReason || "stop";
}

function preferStopReason(
  current: string | undefined,
  incoming: string,
): string {
  const rank = (reason: string | undefined) => {
    switch (reason) {
      case "aborted":
        return 4;
      case "interrupted":
        return 3;
      case "error":
        return 2;
      case "stop":
      case "tool":
      case "end_turn":
      case "":
      case undefined:
        return 0;
      default:
        return 1;
    }
  };
  return rank(current) >= rank(incoming) ? current || incoming : incoming;
}

function addMetrics(
  first: AssistantMetrics | undefined,
  second: AssistantMetrics,
): AssistantMetrics {
  const decodeMs =
    first?.decodeMs != null || second.decodeMs != null
      ? (first?.decodeMs ?? 0) + (second.decodeMs ?? 0)
      : undefined;
  return {
    inputTokens: (first?.inputTokens ?? 0) + second.inputTokens,
    outputTokens: (first?.outputTokens ?? 0) + second.outputTokens,
    cacheReadTokens: (first?.cacheReadTokens ?? 0) + (second.cacheReadTokens ?? 0),
    cacheWriteTokens: (first?.cacheWriteTokens ?? 0) + (second.cacheWriteTokens ?? 0),
    totalTokens: (first?.totalTokens ?? 0) + (second.totalTokens ?? 0),
    provider: first?.provider || second.provider,
    model: first?.model || second.model,
    firstTokenMs: first?.firstTokenMs ?? second.firstTokenMs,
    decodeMs,
  };
}

function scheduleRecord(value: unknown): ScheduleRecord | null {
  if (!value || typeof value !== "object") return null;
  const record = value as Record<string, unknown>;
  if (typeof record.id !== "string" || typeof record.title !== "string") return null;
  return value as ScheduleRecord;
}

function scheduleFromTool(tool: HistoryTool): ScheduleRecord | null {
  if (tool.name !== "schedule_create" && tool.name !== "schedule_edit") return null;
  const details = tool.details as
    | { schedule?: unknown; schedules?: unknown }
    | null
    | undefined;
  if (details) {
    const single = scheduleRecord(details.schedule);
    if (single) return single;
    if (Array.isArray(details.schedules)) {
      const records = details.schedules
        .map(scheduleRecord)
        .filter((value): value is ScheduleRecord => Boolean(value));
      if (records.length === 1) return records[0];
    }
  }
  // Sessions written before `tool/result.meta` carried the schedule still hold
  // the full record as pretty JSON in the tool result text.
  if (tool.content) {
    try {
      return scheduleRecord(JSON.parse(tool.content));
    } catch {
      return null;
    }
  }
  return null;
}

function todoItemsFromDetails(
  details: Record<string, unknown> | null | undefined,
): TodoItem[] | undefined {
  const raw = details?.todos;
  if (!Array.isArray(raw)) return undefined;
  return raw
    .filter((entry): entry is Record<string, unknown> => Boolean(entry) && typeof entry === "object")
    .map((entry, index) => ({
      id: typeof entry.id === "string" ? entry.id : String(index),
      content: typeof entry.content === "string" ? entry.content : "",
      status:
        entry.status === "in_progress" ||
        entry.status === "completed" ||
        entry.status === "cancelled" ||
        entry.status === "pending"
          ? entry.status
          : "pending",
    }));
}

function subagentFromDetails(
  details: Record<string, unknown> | null | undefined,
): SubagentTrace | undefined {
  const raw = details?.subagent;
  if (!raw || typeof raw !== "object") return undefined;
  const record = raw as Record<string, unknown>;
  const name = typeof record.name === "string" ? record.name : "";
  if (!name) return undefined;
  const tools: SubagentTrace["tools"] = [];
  for (const entry of Array.isArray(record.tools) ? record.tools : []) {
    if (typeof entry === "string") {
      tools.push({ name: entry, done: true });
    } else if (entry && typeof entry === "object") {
      const tool = entry as Record<string, unknown>;
      if (typeof tool.name === "string") {
        tools.push({ name: tool.name, done: Boolean(tool.done) });
      }
    }
  }
  return {
    name,
    childId: typeof record.childId === "string" ? record.childId : undefined,
    status: typeof record.status === "string" ? record.status : "inactive",
    text: typeof record.text === "string" ? record.text : "",
    tools,
    reason: typeof record.reason === "string" ? record.reason : undefined,
  };
}

function parseTaskCreatedAt(raw: unknown): string | number | undefined {
  if (typeof raw === "number" && Number.isFinite(raw) && raw > 0) return raw;
  if (typeof raw !== "string") return undefined;
  const trimmed = raw.trim();
  if (!trimmed) return undefined;
  const numeric = Number(trimmed);
  if (Number.isFinite(numeric) && numeric > 0) return numeric;
  return Number.isFinite(Date.parse(trimmed)) ? trimmed : undefined;
}

export function taskCardFromRecord(raw: unknown): TaskCard | undefined {
  if (!raw || typeof raw !== "object") return undefined;
  const record = raw as Record<string, unknown>;
  if (typeof record.taskId !== "number" || typeof record.subAgentId !== "number") {
    return undefined;
  }
  if (typeof record.subAgentName !== "string") return undefined;
  const createdAt = parseTaskCreatedAt(record.createdAt);
  return {
    taskId: record.taskId,
    sessionId: typeof record.sessionId === "string" ? record.sessionId : null,
    subAgentId: record.subAgentId,
    subAgentName: record.subAgentName,
    classId: typeof record.classId === "number" ? record.classId : 0,
    className: typeof record.className === "string" ? record.className : "",
    task: typeof record.task === "string" ? record.task : "",
    ...(typeof record.title === "string" ? { title: record.title } : {}),
    status: typeof record.status === "string" ? record.status : "pending",
    ...(createdAt !== undefined ? { createdAt } : {}),
  };
}

export function taskCardFromDetails(
  details: Record<string, unknown> | null | undefined,
): TaskCard | undefined {
  return taskCardFromRecord(details?.taskCard);
}

/** Every dispatch card on a result: the batch array, else the legacy singular. */
export function taskCardsFromDetails(
  details: Record<string, unknown> | null | undefined,
): TaskCard[] {
  const raw = details?.taskCards;
  if (Array.isArray(raw) && raw.length > 0) {
    return raw
      .map(taskCardFromRecord)
      .filter((card): card is TaskCard => Boolean(card));
  }
  const single = taskCardFromRecord(details?.taskCard);
  return single ? [single] : [];
}

/** One persisted worker completion card, replayed on its own transcript row. */
function taskReportFromRecord(raw: unknown): TaskReportCard | undefined {
  if (!raw || typeof raw !== "object") return undefined;
  const record = raw as Record<string, unknown>;
  if (typeof record.taskId !== "number") return undefined;
  const citations = citationsFromDetails(record);
  return {
    taskId: record.taskId,
    sessionId: typeof record.sessionId === "string" ? record.sessionId : null,
    subAgentId: typeof record.subAgentId === "number" ? record.subAgentId : 0,
    subAgentName:
      typeof record.subAgentName === "string" ? record.subAgentName : "",
    classId: typeof record.classId === "number" ? record.classId : undefined,
    className: typeof record.className === "string" ? record.className : undefined,
    task: typeof record.task === "string" ? record.task : "",
    ...(typeof record.shortTitle === "string"
      ? { shortTitle: record.shortTitle }
      : {}),
    title: typeof record.title === "string" ? record.title : undefined,
    summary: typeof record.summary === "string" ? record.summary : "",
    ...(citations.length > 0 ? { citations } : {}),
    status: typeof record.status === "string" ? record.status : "completed",
  };
}

/** Validate a worker summary stored on a history assistant row. */
export function workerSummaryFromRecord(raw: unknown): WorkerSummary | undefined {
  if (!raw || typeof raw !== "object") return undefined;
  const record = raw as Record<string, unknown>;
  if (typeof record.summary !== "string") return undefined;
  const files = presentedFilesFrom(record.files);
  const citations = citationsFromDetails(record);
  return {
    title: typeof record.title === "string" ? record.title : undefined,
    summary: record.summary,
    ...(files.length > 0 ? { files } : {}),
    ...(citations.length > 0 ? { citations } : {}),
  };
}

function workspaceDiffFromRecord(raw: unknown): WorkspaceFileDiff | undefined {
  if (!raw || typeof raw !== "object") return undefined;
  const record = raw as Record<string, unknown>;
  if (typeof record.kind !== "string") return undefined;
  const hunks = Array.isArray(record.hunks)
    ? record.hunks.flatMap((entry) => {
        if (!entry || typeof entry !== "object") return [];
        const hunk = entry as Record<string, unknown>;
        if (!Array.isArray(hunk.lines)) return [];
        const lines = hunk.lines.filter(
          (line): line is string => typeof line === "string",
        );
        return [
          {
            oldStart: typeof hunk.oldStart === "number" ? hunk.oldStart : 1,
            oldLines: typeof hunk.oldLines === "number" ? hunk.oldLines : 0,
            newStart: typeof hunk.newStart === "number" ? hunk.newStart : 1,
            newLines: typeof hunk.newLines === "number" ? hunk.newLines : 0,
            lines,
          },
        ];
      })
    : [];
  return {
    kind: record.kind,
    before: Boolean(record.before),
    after: Boolean(record.after),
    hunks,
    coarse: Boolean(record.coarse),
  };
}

function workspaceFileFromRecord(raw: unknown): WorkspaceChangedFile | undefined {
  if (!raw || typeof raw !== "object") return undefined;
  const record = raw as Record<string, unknown>;
  if (typeof record.path !== "string" || typeof record.display !== "string") {
    return undefined;
  }
  return {
    path: record.path,
    display: record.display,
    added: typeof record.added === "number" ? record.added : 0,
    deleted: typeof record.deleted === "number" ? record.deleted : 0,
    ...(record.binary === true ? { binary: true } : {}),
    ...(record.oversized === true ? { oversized: true } : {}),
    ...(record.diff ? { diff: workspaceDiffFromRecord(record.diff) ?? null } : {}),
  };
}

/** Validate and normalize a stored `workspaceChanges` summary. */
export function workspaceChangesFromRecord(
  raw: unknown,
): WorkspaceChangesSummary | undefined {
  if (!raw || typeof raw !== "object") return undefined;
  const record = raw as Record<string, unknown>;
  const files = Array.isArray(record.files)
    ? record.files
        .map(workspaceFileFromRecord)
        .filter((file): file is WorkspaceChangedFile => Boolean(file))
    : [];
  if (files.length === 0) return undefined;
  return {
    turn: typeof record.turn === "number" ? record.turn : 0,
    cwd: typeof record.cwd === "string" ? record.cwd : "",
    files,
    total: typeof record.total === "number" ? record.total : files.length,
    added:
      typeof record.added === "number"
        ? record.added
        : files.reduce((sum, file) => sum + file.added, 0),
    deleted:
      typeof record.deleted === "number"
        ? record.deleted
        : files.reduce((sum, file) => sum + file.deleted, 0),
    snapshot:
      record.snapshot && typeof record.snapshot === "object"
        ? {
            before:
              typeof (record.snapshot as Record<string, unknown>).before === "string"
                ? ((record.snapshot as Record<string, unknown>).before as string)
                : "",
            after:
              typeof (record.snapshot as Record<string, unknown>).after === "string"
                ? ((record.snapshot as Record<string, unknown>).after as string)
                : "",
          }
        : null,
  };
}

/** Keep the lead reply's process, metrics and text; take the completion card. */
function foldReportIntoReply(
  reportRow: AssistantEntry,
  reply: AssistantEntry,
): AssistantEntry {
  return {
    ...reply,
    taskReports: [
      ...reportRow.taskReports,
      ...reply.taskReports.filter(
        (report) =>
          !reportRow.taskReports.some((value) => value.taskId === report.taskId),
      ),
    ],
    presented: mergePresentedFiles(reportRow.presented, reply.presented),
    workspaceChanges: [
      ...(reportRow.workspaceChanges ?? []),
      ...(reply.workspaceChanges ?? []),
    ],
    citations: mergeCitations(reportRow.citations, reply.citations),
  };
}

/**
 * One stored assistant message is one thinking/tool run followed by its reply.
 * Grouping keeps consecutive messages in one turn, but never reorders their
 * process and text runs.
 */
function messageBlocks(
  item: AssistantItem,
  entryIndex: number,
  prefix: string,
): {
  blocks: TurnBlock[];
  cards: ScheduleRecord[];
  planCards: PlanCard[];
  taskCards: TaskCard[];
  taskReports: TaskReportCard[];
  presented: PresentedFile[];
  workspaceChanges: WorkspaceChangesSummary[];
  citations: Citation[];
  appMessages: AppMessageRecord[];
} {
  const blocks: TurnBlock[] = [];
  const cards: ScheduleRecord[] = [];
  const planCards: PlanCard[] = [];
  const taskCards: TaskCard[] = [];
  const taskReports: TaskReportCard[] = [];
  const workspaceChanges: WorkspaceChangesSummary[] = [];
  const appMessages = normalizeAppMessages(item.appMessages);
  const report = item.taskReport ? taskReportFromRecord(item.taskReport) : undefined;
  if (report) taskReports.push(report);
  const changes = workspaceChangesFromRecord(item.workspaceChanges);
  if (changes) workspaceChanges.push(changes);
  let presented: PresentedFile[] = presentedFilesFrom(item.presented);
  if (report) presented = stampPresentedTaskId(presented, report.taskId);
  let citations: Citation[] = citationsFromDetails({ citations: item.citations });
  const steps: Step[] = [];
  const base = `history-${prefix}${entryIndex}`;

  if (item.thinking?.trim()) {
    steps.push({
      kind: "thinking",
      id: `${base}-thinking`,
      text: item.thinking,
      running: false,
    });
  }

  for (const tool of item.tools || []) {
    // A worker report's synthetic `present` is only here to rebuild the file
    // cards. The completion card is the reply, so that tool does not become a
    // process row the way a live `present` call would.
    if (!(report && tool.name === "present")) {
      steps.push(toolStep(tool));
    }
    const schedule = scheduleFromTool(tool);
    if (schedule && !cards.some((value) => value.id === schedule.id)) {
      cards.push(schedule);
    }
    const planCard = planCardFromTool(tool);
    if (planCard) {
      // A revision makes the newer card authoritative.
      planCards.splice(0, planCards.length, planCard);
    }
    const files = presentedFromTool(tool);
    if (files.length > 0) {
      presented = mergePresentedFiles(
        presented,
        report ? stampPresentedTaskId(files, report.taskId) : files,
      );
    }
    citations = mergeCitations(citations, citationsFromDetails(tool.details));
    const dispatched = taskCardsFromDetails(tool.details as
      | Record<string, unknown>
      | null
      | undefined);
    for (const taskCard of dispatched) {
      if (!taskCards.some((value) => value.taskId === taskCard.taskId)) {
        taskCards.push(taskCard);
      }
    }
  }

  if (steps.length > 0) {
    blocks.push({ kind: "process", id: `${base}-process`, steps } satisfies ProcessBlock);
  }
  // The completion row stays compact; the worker summary belongs to the task
  // detail/card data, never a second markdown reply on the main transcript.
  if (item.text && !report) {
    blocks.push({ kind: "text", id: `${base}-text`, text: item.text } satisfies TextBlock);
  }

  return {
    blocks,
    cards,
    planCards,
    taskCards,
    taskReports,
    presented,
    workspaceChanges,
    citations,
    appMessages,
  };
}

function hasCountBuckets(buckets: ProcessCountBuckets): boolean {
  return (
    (buckets.commands ?? 0) > 0 ||
    (buckets.edits ?? 0) > 0 ||
    (buckets.thoughts ?? 0) > 0 ||
    (buckets.reads ?? 0) > 0 ||
    (buckets.tools ?? 0) > 0
  );
}

function addCountBuckets(
  first?: ProcessCountBuckets,
  second?: ProcessCountBuckets,
): ProcessCountBuckets | undefined {
  if (!first) {
    return second && hasCountBuckets(second) ? { ...second } : undefined;
  }
  if (!second) return hasCountBuckets(first) ? { ...first } : undefined;
  const merged: ProcessCountBuckets = {};
  const commands = (first.commands ?? 0) + (second.commands ?? 0);
  const edits = (first.edits ?? 0) + (second.edits ?? 0);
  const thoughts = (first.thoughts ?? 0) + (second.thoughts ?? 0);
  const reads = (first.reads ?? 0) + (second.reads ?? 0);
  const tools = (first.tools ?? 0) + (second.tools ?? 0);
  if (commands > 0) merged.commands = commands;
  if (edits > 0) merged.edits = edits;
  if (thoughts > 0) merged.thoughts = thoughts;
  if (reads > 0) merged.reads = reads;
  if (tools > 0) merged.tools = tools;
  return hasCountBuckets(merged) ? merged : undefined;
}

function outlineProcess(item: AssistantItem): {
  counts?: ProcessCountBuckets;
  pending: boolean;
  seqs: number[];
} {
  const process = item.process;
  if (!process) return { pending: false, seqs: [] };
  const { pending, ...counts } = process;
  const seqs =
    pending && typeof item.seq === "number" && Number.isFinite(item.seq)
      ? [item.seq]
      : [];
  return {
    counts: hasCountBuckets(counts) ? counts : undefined,
    pending: Boolean(pending),
    seqs,
  };
}

export type ProcessTurnPayload = {
  seq: number;
  thinking?: string;
  tools?: HistoryTool[];
};

/** Accept a turn payload, or extract one assistant row if the server ignored `view=turn`. */
export function normalizePreviewTurn(data: unknown, seq: number): ProcessTurnPayload {
  if (!data || typeof data !== "object") {
    return { seq, thinking: "", tools: [] };
  }
  const record = data as Record<string, unknown>;
  if (Array.isArray(record.messages)) {
    const item = record.messages.find(
      (message): message is AssistantItem =>
        Boolean(message) &&
        typeof message === "object" &&
        (message as AssistantItem).role === "assistant" &&
        (message as AssistantItem).seq === seq,
    );
    return {
      seq,
      thinking: item?.thinking ?? "",
      tools: item?.tools ?? [],
    };
  }
  return {
    seq: typeof record.seq === "number" ? record.seq : seq,
    thinking: typeof record.thinking === "string" ? record.thinking : "",
    tools: Array.isArray(record.tools) ? (record.tools as HistoryTool[]) : [],
  };
}

function processSteps(blocks: readonly TurnBlock[]): Step[] {
  return blocks.flatMap((block) => (block.kind === "process" ? block.steps : []));
}

/** Overlay live tool state onto historical steps and append in-flight extras. */
function mergeLiveProcessSteps(historical: Step[], live: Step[]): Step[] {
  const liveTools = new Map<string, Step>();
  for (const step of live) {
    if (step.kind === "tool") liveTools.set(step.id, step);
  }
  const historicalToolIds = new Set<string>();
  const merged: Step[] = [];
  for (const step of historical) {
    if (step.kind === "tool") {
      historicalToolIds.add(step.id);
      merged.push(liveTools.get(step.id) ?? step);
    } else {
      merged.push(step);
    }
  }
  for (const step of live) {
    if (step.kind === "tool" && !historicalToolIds.has(step.id)) {
      merged.push(step);
    } else if (step.kind === "thinking" && step.running) {
      merged.push(step);
    }
  }
  return merged;
}

/**
 * A live overlay keeps every inner round in one process group so reopening a
 * running task still shows earlier commands under 正在思考, matching a card
 * that was never closed. Settled rows keep one group per seq.
 */
function liveProcessBlocks(
  historical: ProcessBlock[],
  existing: readonly TurnBlock[],
): ProcessBlock[] {
  const liveSteps = processSteps(existing);
  const historicalSteps = historical.flatMap((block) => block.steps);
  const steps = mergeLiveProcessSteps(historicalSteps, liveSteps);
  if (steps.length === 0) return [];
  const current = [...existing].reverse().find((block) => block.kind === "process");
  return [
    {
      kind: "process",
      id: current && current.kind === "process" ? current.id : (historical[0]?.id ?? "live-process"),
      steps,
    },
  ];
}

/** Fill one overlay row's process groups from `view=turn` payloads. */
export function applyProcessTurns(
  entry: AssistantEntry,
  turns: ProcessTurnPayload[],
): AssistantEntry {
  if (turns.length === 0) {
    return {
      ...entry,
      processPending: false,
      processSeqs: undefined,
    };
  }
  const textBlocks = entry.blocks.filter(
    (block): block is TextBlock => block.kind === "text",
  );
  const filled = turns.map((turn, index) =>
    messageBlocks(
      {
        role: "assistant",
        seq: turn.seq,
        text: "",
        thinking: turn.thinking ?? "",
        tools: turn.tools ?? [],
        timestamp: 0,
        stopReason: "stop",
      },
      index,
      `turn-${turn.seq}-`,
    ),
  );
  const historicalProcess = filled.flatMap((part) =>
    part.blocks.filter((block): block is ProcessBlock => block.kind === "process"),
  );
  const live = entry.live && !entry.finalized;
  const processBlocks = live
    ? liveProcessBlocks(historicalProcess, entry.blocks)
    : historicalProcess.length > 0
      ? historicalProcess
      : entry.blocks.filter((block): block is ProcessBlock => block.kind === "process");
  const blocks: TurnBlock[] = [];
  const count = Math.max(processBlocks.length, textBlocks.length);
  for (let index = 0; index < count; index += 1) {
    const process = processBlocks[index];
    const text = textBlocks[index];
    if (process) blocks.push(process);
    if (text) blocks.push(text);
  }
  let cards = [...entry.cards];
  let planCards = [...entry.planCards];
  let taskCards = [...entry.taskCards];
  let taskReports = [...entry.taskReports];
  let presented = [...entry.presented];
  let workspaceChanges = [...(entry.workspaceChanges ?? [])];
  let citations = [...entry.citations];
  for (const part of filled) {
    for (const card of part.cards) {
      if (!cards.some((value) => value.id === card.id)) cards.push(card);
    }
    if (part.planCards.length > 0) planCards = part.planCards;
    for (const taskCard of part.taskCards) {
      if (!taskCards.some((value) => value.taskId === taskCard.taskId)) {
        taskCards.push(taskCard);
      }
    }
    for (const report of part.taskReports) {
      if (!taskReports.some((value) => value.taskId === report.taskId)) {
        taskReports.push(report);
      }
    }
    presented = mergePresentedFiles(presented, part.presented);
    workspaceChanges = [...workspaceChanges, ...part.workspaceChanges];
    citations = mergeCitations(citations, part.citations);
  }
  const loaded = new Set(turns.map((turn) => turn.seq));
  const remaining = (entry.processSeqs ?? []).filter((seq) => !loaded.has(seq));
  return {
    ...entry,
    blocks,
    cards,
    planCards,
    taskCards,
    taskReports,
    presented,
    workspaceChanges,
    citations,
    processPending: remaining.length > 0,
    processSeqs: remaining.length > 0 ? remaining : undefined,
  };
}

function toolStep(tool: HistoryTool): Step {
  const details = (tool.details as Record<string, unknown> | null | undefined) || null;
  return {
    kind: "tool",
    id: tool.id,
    name: tool.name,
    args: tool.args || {},
    content: tool.content || "",
    isError: Boolean(tool.isError),
    running: false,
    details,
    // Details win over the call args: a `merge: true` todo call only carries
    // its delta, while `details.todos` is the full persisted list.
    todos: todoItemsFromDetails(details),
    subagent: subagentFromDetails(details),
  };
}

export function historyToEntries(
  payload: HistoryPayload,
  idPrefix = "",
): {
  entries: Entry[];
  schedules: ScheduleRecord[];
  stats: SessionStats;
} {
  const schedules = Array.isArray(payload?.schedules) ? payload.schedules : [];
  const stats = normalizeSessionStats(payload?.stats);
  const prefix = idPrefix ? `${idPrefix}-` : "";
  const entries: Entry[] = [];
  let index = 0;
  // The human prompt that opened the current round. A folded assistant run
  // measures its wall clock from here, not from the last model call.
  let roundStart: number | null = null;

  for (const item of payload?.messages || []) {
    if (item.role === "compact") {
      entries.push({
        kind: "compact",
        id: `history-${prefix}compact-${index++}`,
        timestamp: item.timestamp,
        count: item.count || 0,
        summary: item.summary || "",
      });
      continue;
    }

    if (item.role === "job") {
      const step = jobToolStep({
        jobId: item.jobId,
        kind: item.jobKind || "",
        label: item.label || "",
        status: item.status || "",
        output: item.output ?? null,
      });
      const previous = entries[entries.length - 1];
      if (previous && previous.kind === "assistant") {
        const next = startTool(previous, step);
        const wall = Math.max(0, item.timestamp - previous.startedAt);
        entries[entries.length - 1] =
          wall > (next.durationMs ?? 0) ? { ...next, durationMs: wall } : next;
      } else {
        // A job notice can open a transcript on its own (or follow the user
        // row). Give it a process-only assistant row so the following run
        // merges into the same turn.
        const entryIndex = index++;
        const startedAt = roundStart ?? item.timestamp;
        entries.push({
          kind: "assistant",
          id: `history-${prefix}assistant-${entryIndex}`,
          blocks: [
            { kind: "process", id: `history-${prefix}job-${entryIndex}`, steps: [step] },
          ],
          cards: [],
          planCards: [],
          taskCards: [],
          taskReports: [],
          presented: [],
          workspaceChanges: [],
          citations: [],
          live: false,
          startedAt,
          durationMs: Math.max(0, item.timestamp - startedAt),
          stopReason: "stop",
          finalized: true,
        });
      }
      continue;
    }

    if (item.role === "user") {
      roundStart = item.timestamp;
      const reminder = item.reminder;
      if (reminder) {
        const schedule =
          (reminder.scheduleId
            ? schedules.find((value) => value.id === reminder.scheduleId)
            : undefined) ||
          (reminder.title
            ? schedules.find((value) => value.title === reminder.title)
            : undefined) || {
            id: reminder.scheduleId || `reminder-${index}`,
            title: reminder.title || "自动提醒",
            prompt: reminder.prompt || "",
            rrule: "",
            target: "this_session",
            frequency: "已触发",
            timeZone: "",
            createdAt: item.timestamp,
            updatedAt: item.timestamp,
            nextAt: null,
            lastFiredAt: null,
            lastOccurrenceAt: null,
          };
        entries.push({
          kind: "reminder",
          id: `history-${prefix}reminder-${index++}`,
          schedule: { ...schedule, prompt: reminder.prompt || schedule.prompt },
          occurrenceAt: reminder.occurrenceAt ?? item.timestamp,
          prompt: reminder.prompt || "",
        });
      } else {
        entries.push({
          kind: "user",
          id: `history-${prefix}user-${index++}`,
          text: item.text || "",
          timestamp: item.timestamp,
          attachments: item.attachments?.length ? item.attachments : undefined,
          plan: Boolean(item.plan),
        });
      }
      continue;
    }

    const entryIndex = index++;
    const {
      blocks,
      cards,
      planCards,
      taskCards,
      taskReports,
      presented,
      workspaceChanges,
      citations,
      appMessages,
    } = messageBlocks(item, entryIndex, prefix);
    // Every settled row gets metrics so the usage chip is never missing,
    // including older transcripts that omitted a usage object.
    const usage = item.usage;
    const metrics: AssistantMetrics = {
      inputTokens: usage?.inputTokens ?? 0,
      outputTokens: usage?.outputTokens ?? 0,
      cacheReadTokens: usage?.cacheReadTokens ?? 0,
      cacheWriteTokens: usage?.cacheWriteTokens ?? 0,
      totalTokens: usage?.totalTokens ?? 0,
      provider: usage?.provider,
      model: usage?.model,
      firstTokenMs: usage?.firstTokenMs,
      decodeMs: usage?.decodeMs,
    };
    const durationMs = usage?.durationMs ?? 0;
    const startedAt = roundStart ?? item.timestamp;
    const wallClock = Math.max(0, item.timestamp - startedAt);
    const reportDurationMs =
      item.taskReport && typeof usage?.durationMs === "number"
        ? usage.durationMs
        : null;
    const workerSummary = workerSummaryFromRecord(item.workerSummary);
    const process = outlineProcess(item);

    const assistant: AssistantEntry = {
      kind: "assistant",
      id: `history-${prefix}assistant-${entryIndex}`,
      blocks,
      cards,
      planCards,
      taskCards,
      taskReports,
      presented,
      workspaceChanges,
      ...(workerSummary ? { workerSummary } : {}),
      ...(appMessages.length > 0 ? { appMessages } : {}),
      citations,
      live: false,
      startedAt,
      durationMs:
        reportDurationMs !== null
          ? reportDurationMs
          : wallClock > 0
            ? wallClock
            : durationMs,
      stopReason: historyStopReason(item),
      error: item.error || undefined,
      finalized: true,
      metrics,
      ...(process.counts ? { processCounts: process.counts } : {}),
      ...(process.pending ? { processPending: true } : {}),
      ...(process.seqs.length > 0 ? { processSeqs: process.seqs } : {}),
    };

    const previous = entries[entries.length - 1];
    // A card-only completion is not a lead reply. Fold it into the next
    // assistant (the short answer) so the transcript stays one round. Do not
    // glue it onto an earlier unrelated reply such as a time answer.
    if (previous?.kind === "assistant" && isReportOnlyAssistant(previous)) {
      entries[entries.length - 1] = foldReportIntoReply(previous, assistant);
      continue;
    }
    const isolated = Boolean(item.taskReport);
    if (previous && previous.kind === "assistant" && !isolated) {
      const groupWall = Math.max(0, item.timestamp - previous.startedAt);
      const mergedAppMessages = mergeAppMessages(
        previous.appMessages,
        appMessages,
      );
      entries[entries.length - 1] = {
        ...previous,
        blocks: [...previous.blocks, ...blocks],
        ...(mergedAppMessages.length > 0
          ? { appMessages: mergedAppMessages }
          : {}),
        cards: [
          ...previous.cards,
          ...cards.filter(
            (card) => !previous.cards.some((value) => value.id === card.id),
          ),
        ],
        planCards: planCards.length > 0 ? planCards : previous.planCards,
        taskCards: [
          ...previous.taskCards,
          ...taskCards.filter(
            (card) => !previous.taskCards.some((value) => value.taskId === card.taskId),
          ),
        ],
        taskReports: [
          ...previous.taskReports,
          ...taskReports.filter(
            (report) =>
              !previous.taskReports.some((value) => value.taskId === report.taskId),
          ),
        ],
        presented: mergePresentedFiles(previous.presented, presented),
        workspaceChanges: [
          ...(previous.workspaceChanges ?? []),
          ...workspaceChanges,
        ],
        ...(workerSummary ? { workerSummary } : {}),
        citations: mergeCitations(previous.citations, citations),
        stopReason: preferStopReason(
          previous.stopReason,
          historyStopReason(item),
        ),
        error: item.error || previous.error,
        durationMs: groupWall > 0 ? groupWall : durationMs || previous.durationMs,
        metrics: addMetrics(previous.metrics, metrics),
        processCounts: addCountBuckets(previous.processCounts, process.counts),
        processPending: Boolean(previous.processPending || process.pending),
        processSeqs:
          (previous.processSeqs?.length ?? 0) > 0 || process.seqs.length > 0
            ? [...(previous.processSeqs ?? []), ...process.seqs]
            : undefined,
      };
      continue;
    }

    entries.push(assistant);
  }

  const last = entries[entries.length - 1];
  const prior = entries[entries.length - 2];
  if (
    last?.kind === "assistant" &&
    prior?.kind === "assistant" &&
    isReportOnlyAssistant(last) &&
    last.taskReports.some((report) =>
      prior.taskCards.some((card) => card.taskId === report.taskId),
    )
  ) {
    entries.splice(entries.length - 2, 2, foldReportIntoReply(last, prior));
  }

  return { entries: normalizeCompactRows(entries), schedules, stats };
}
