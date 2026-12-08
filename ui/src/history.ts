import type {
  AssistantEntry,
  AssistantMetrics,
  Entry,
  HistoryItem,
  HistoryPayload,
  HistoryTool,
  ProcessBlock,
  ScheduleRecord,
  Step,
  TextBlock,
  TurnBlock,
} from "./types";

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

function scheduleFromTool(tool: { name: string; details?: unknown }): ScheduleRecord | null {
  if (tool.name !== "schedule_create" && tool.name !== "schedule_edit") return null;
  const details = tool.details as
    | { schedule?: ScheduleRecord; schedules?: ScheduleRecord[] }
    | null
    | undefined;
  if (!details) return null;
  if (details.schedule) return details.schedule;
  if (details.schedules?.length === 1) return details.schedules[0];
  return null;
}

/**
 * One stored assistant message is one thinking/tool run followed by its reply.
 * Grouping keeps consecutive messages in one turn, but never reorders their
 * process and text runs.
 */
function messageBlocks(
  item: AssistantItem,
  entryIndex: number,
): { blocks: TurnBlock[]; cards: ScheduleRecord[] } {
  const blocks: TurnBlock[] = [];
  const cards: ScheduleRecord[] = [];
  const steps: Step[] = [];
  const base = `history-${entryIndex}`;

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
  }

  if (steps.length > 0) {
    blocks.push({ kind: "process", id: `${base}-process`, steps } satisfies ProcessBlock);
  }
  if (item.text) {
    blocks.push({ kind: "text", id: `${base}-text`, text: item.text } satisfies TextBlock);
  }

  return { blocks, cards };
}

function toolStep(tool: HistoryTool): Step {
  return {
    kind: "tool",
    id: tool.id,
    name: tool.name,
    args: tool.args || {},
    content: tool.content || "",
    isError: Boolean(tool.isError),
    running: false,
    details: (tool.details as Record<string, unknown> | null | undefined) || null,
  };
}

export function historyToEntries(payload: HistoryPayload): {
  entries: Entry[];
  schedules: ScheduleRecord[];
} {
  const schedules = Array.isArray(payload?.schedules) ? payload.schedules : [];
  const entries: Entry[] = [];
  let index = 0;

  for (const item of payload?.messages || []) {
    if (item.role === "user") {
      const reminder = item.reminder;
      if (reminder) {
        const schedule =
          schedules.find((value) => value.id === reminder.scheduleId) || {
            id: reminder.scheduleId || `reminder-${index}`,
            title: "自动提醒",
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
          id: `history-reminder-${index++}`,
          schedule: { ...schedule, prompt: reminder.prompt || schedule.prompt },
          occurrenceAt: reminder.occurrenceAt || item.timestamp,
          prompt: reminder.prompt || "",
        });
      } else {
        entries.push({
          kind: "user",
          id: `history-user-${index++}`,
          text: item.text || "",
          timestamp: item.timestamp,
          attachments: item.attachments?.length ? item.attachments : undefined,
        });
      }
      continue;
    }

    const entryIndex = index++;
    const { blocks, cards } = messageBlocks(item, entryIndex);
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
        stopReason: item.stopReason || previous.stopReason,
        error: item.error || previous.error,
        durationMs: durationMs || previous.durationMs,
        metrics: addMetrics(previous.metrics, metrics),
      };
      continue;
    }

    const assistant: AssistantEntry = {
      kind: "assistant",
      id: `history-assistant-${entryIndex}`,
      blocks,
      cards,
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

  return { entries, schedules };
}
