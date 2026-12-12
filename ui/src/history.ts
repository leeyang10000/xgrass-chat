import type {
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
  QuestionAnswer,
  QuestionResult,
  QuestionSpec,
  ScheduleRecord,
  SessionStats,
  Step,
  SubagentTrace,
  TaskCard,
  TextBlock,
  TodoItem,
  TurnBlock,
} from "./types";
import { answersSkipped, questionTitle } from "./question.ts";
import { citationsFromDetails, mergeCitations } from "./citations.ts";
import { planCardFromTool } from "./plan.ts";
import { mergePresentedFiles, presentedFromTool } from "./present.ts";
import { jobToolStep, startTool } from "./turns.ts";
import { normalizeSessionStats } from "./session-stats.ts";

type AssistantItem = Extract<HistoryItem, { role: "assistant" }>;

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

export function taskCardFromDetails(
  details: Record<string, unknown> | null | undefined,
): TaskCard | undefined {
  const raw = details?.taskCard;
  if (!raw || typeof raw !== "object") return undefined;
  const record = raw as Record<string, unknown>;
  if (typeof record.taskId !== "number" || typeof record.subAgentId !== "number") {
    return undefined;
  }
  if (typeof record.subAgentName !== "string") return undefined;
  return {
    taskId: record.taskId,
    sessionId: typeof record.sessionId === "string" ? record.sessionId : null,
    subAgentId: record.subAgentId,
    subAgentName: record.subAgentName,
    classId: typeof record.classId === "number" ? record.classId : 0,
    className: typeof record.className === "string" ? record.className : "",
    task: typeof record.task === "string" ? record.task : "",
    status: typeof record.status === "string" ? record.status : "pending",
  };
}

function questionSpecs(value: unknown): QuestionSpec[] {
  if (!Array.isArray(value)) return [];
  const specs: QuestionSpec[] = [];
  value.forEach((raw, index) => {
    if (!raw || typeof raw !== "object") return;
    const record = raw as Record<string, unknown>;
    if (typeof record.question !== "string") return;
    const options = Array.isArray(record.options)
      ? record.options.flatMap((option) => {
          if (!option || typeof option !== "object") return [];
          const entry = option as Record<string, unknown>;
          if (typeof entry.label !== "string") return [];
          return [
            {
              label: entry.label,
              description:
                typeof entry.description === "string" ? entry.description : undefined,
            },
          ];
        })
      : [];
    specs.push({
      id:
        typeof record.id === "string" && record.id.trim()
          ? record.id
          : `q${index + 1}`,
      question: record.question,
      header: typeof record.header === "string" ? record.header : "",
      options,
      multi_select: Boolean(record.multi_select),
    });
  });
  return specs;
}

function questionAnswers(value: unknown): QuestionAnswer[] {
  if (!Array.isArray(value)) return [];
  return value.flatMap((raw) => {
    if (!raw || typeof raw !== "object") return [];
    const record = raw as Record<string, unknown>;
    if (typeof record.id !== "string") return [];
    const selected = Array.isArray(record.selected)
      ? record.selected.filter((item): item is string => typeof item === "string")
      : [];
    return [{ id: record.id, selected }];
  });
}

/**
 * Rebuild an answered or skipped `ask_user_question` from its tool record:
 * the call args carry the questions and the pretty-JSON result carries the
 * answers. A cancellation that had already shown a card still says skipped;
 * other failures never opened a card, so they stay plain tool steps.
 */
function questionFromTool(tool: HistoryTool, timestamp: number): QuestionResult | null {
  if (tool.name !== "ask_user_question") return null;
  const questions = questionSpecs(tool.args?.questions);
  if (questions.length === 0) return null;
  let answers: QuestionAnswer[] = [];
  let hasResult = false;
  if (tool.content) {
    try {
      const parsed = JSON.parse(tool.content) as { answers?: unknown } | null;
      if (parsed && typeof parsed === "object" && "answers" in parsed) {
        answers = questionAnswers(parsed.answers);
        hasResult = true;
      }
    } catch {
      // A cancelled call reports plain text; the card still says skipped.
    }
  }
  if (tool.isError && !hasResult && tool.content !== "question was cancelled") {
    return null;
  }
  return {
    id: tool.id,
    title: questionTitle(questions),
    questions,
    answers,
    skipped: answersSkipped(answers),
    timestamp,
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
  presented: PresentedFile[];
  questions: QuestionResult[];
  citations: Citation[];
} {
  const blocks: TurnBlock[] = [];
  const cards: ScheduleRecord[] = [];
  const planCards: PlanCard[] = [];
  const taskCards: TaskCard[] = [];
  let presented: PresentedFile[] = [];
  const questions: QuestionResult[] = [];
  let citations: Citation[] = [];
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
    steps.push(toolStep(tool));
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
      presented = mergePresentedFiles(presented, files);
    }
    citations = mergeCitations(citations, citationsFromDetails(tool.details));
    const question = questionFromTool(tool, item.timestamp);
    if (question && !questions.some((value) => value.id === question.id)) {
      questions.push(question);
    }
    const taskCard = taskCardFromDetails(tool.details as
      | Record<string, unknown>
      | null
      | undefined);
    if (taskCard && !taskCards.some((value) => value.taskId === taskCard.taskId)) {
      taskCards.push(taskCard);
    }
  }

  if (steps.length > 0) {
    blocks.push({ kind: "process", id: `${base}-process`, steps } satisfies ProcessBlock);
  }
  if (item.text) {
    blocks.push({ kind: "text", id: `${base}-text`, text: item.text } satisfies TextBlock);
  }

  return { blocks, cards, planCards, taskCards, presented, questions, citations };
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
        entries[entries.length - 1] = startTool(previous, step);
      } else {
        // A job notice can open a transcript on its own (or follow the user
        // row). Give it a process-only assistant row so the following run
        // merges into the same turn.
        const entryIndex = index++;
        entries.push({
          kind: "assistant",
          id: `history-${prefix}assistant-${entryIndex}`,
          blocks: [
            { kind: "process", id: `history-${prefix}job-${entryIndex}`, steps: [step] },
          ],
          cards: [],
          planCards: [],
          taskCards: [],
          presented: [],
          questions: [],
          citations: [],
          live: false,
          startedAt: item.timestamp,
          durationMs: 0,
          stopReason: "stop",
          finalized: true,
        });
      }
      continue;
    }

    if (item.role === "user") {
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
    const { blocks, cards, planCards, taskCards, presented, questions, citations } =
      messageBlocks(item, entryIndex, prefix);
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

    const previous = entries[entries.length - 1];
    if (previous && previous.kind === "assistant") {
      entries[entries.length - 1] = {
        ...previous,
        blocks: [...previous.blocks, ...blocks],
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
        presented: mergePresentedFiles(previous.presented, presented),
        questions: [
          ...previous.questions,
          ...questions.filter(
            (question) => !previous.questions.some((value) => value.id === question.id),
          ),
        ],
        citations: mergeCitations(previous.citations, citations),
        stopReason: item.stopReason || previous.stopReason,
        error: item.error || previous.error,
        durationMs: durationMs || previous.durationMs,
        metrics: addMetrics(previous.metrics, metrics),
      };
      continue;
    }

    const assistant: AssistantEntry = {
      kind: "assistant",
      id: `history-${prefix}assistant-${entryIndex}`,
      blocks,
      cards,
      planCards,
      taskCards,
      presented,
      questions,
      citations,
      live: false,
      startedAt: item.timestamp,
      durationMs,
      stopReason: item.stopReason || "stop",
      error: item.error || undefined,
      finalized: true,
      metrics,
    };
    entries.push(assistant);
  }

  return { entries, schedules, stats };
}
