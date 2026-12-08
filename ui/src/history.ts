import type {
  AssistantEntry,
  Entry,
  HistoryItem,
  HistoryPayload,
  ScheduleRecord,
  Step,
} from "./types";
import { joinText } from "./format";

interface MergedAssistant extends Extract<HistoryItem, { role: "assistant" }> {}

function mergeUsage(
  first: MergedAssistant["usage"],
  second: MergedAssistant["usage"],
): MergedAssistant["usage"] {
  if (!first && !second) return undefined;
  return {
    inputTokens: (first?.inputTokens ?? 0) + (second?.inputTokens ?? 0),
    outputTokens: (first?.outputTokens ?? 0) + (second?.outputTokens ?? 0),
    cacheReadTokens: (first?.cacheReadTokens ?? 0) + (second?.cacheReadTokens ?? 0),
    cacheWriteTokens: (first?.cacheWriteTokens ?? 0) + (second?.cacheWriteTokens ?? 0),
    totalTokens: (first?.totalTokens ?? 0) + (second?.totalTokens ?? 0),
  };
}

function groupItems(items: HistoryItem[]): HistoryItem[] {
  const grouped: HistoryItem[] = [];
  for (const item of items) {
    if (item.role !== "assistant") {
      grouped.push(item);
      continue;
    }
    const previous = grouped[grouped.length - 1];
    if (!previous || previous.role !== "assistant") {
      grouped.push({ ...item, tools: [...(item.tools || [])] });
      continue;
    }
    const merged: MergedAssistant = {
      ...previous,
      text: joinText(previous.text, item.text),
      thinking: joinText(previous.thinking, item.thinking),
      tools: [...previous.tools, ...(item.tools || [])],
      stopReason: item.stopReason || previous.stopReason,
      error: item.error || previous.error,
      usage: mergeUsage(previous.usage, item.usage),
    };
    grouped[grouped.length - 1] = merged;
  }
  return grouped;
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

export function historyToEntries(payload: HistoryPayload): {
  entries: Entry[];
  schedules: ScheduleRecord[];
} {
  const schedules = Array.isArray(payload?.schedules) ? payload.schedules : [];
  const entries: Entry[] = [];
  let index = 0;

  for (const item of groupItems(payload?.messages || [])) {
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

    const steps: Step[] = [];
    if (item.thinking?.trim()) {
      steps.push({
        kind: "thinking",
        id: `history-thinking-${index}`,
        text: item.thinking,
        running: false,
      });
    }
    const cards: ScheduleRecord[] = [];
    for (const tool of item.tools || []) {
      steps.push({
        kind: "tool",
        id: tool.id,
        name: tool.name,
        args: tool.args || {},
        content: tool.content || "",
        isError: Boolean(tool.isError),
        running: false,
        details: (tool.details as Record<string, unknown> | null | undefined) || null,
      });
      const schedule = scheduleFromTool(tool);
      if (schedule && !cards.some((value) => value.id === schedule.id)) {
        cards.push(schedule);
      }
    }

    const usage = item.usage;
    const hasUsage =
      usage &&
      (usage.inputTokens > 0 ||
        usage.outputTokens > 0 ||
        (usage.cacheReadTokens ?? 0) > 0 ||
        (usage.cacheWriteTokens ?? 0) > 0 ||
        (usage.totalTokens ?? 0) > 0);
    const metrics = hasUsage
      ? {
          inputTokens: usage.inputTokens,
          outputTokens: usage.outputTokens,
          cacheReadTokens: usage.cacheReadTokens,
          cacheWriteTokens: usage.cacheWriteTokens,
          totalTokens: usage.totalTokens,
        }
      : undefined;

    const assistant: AssistantEntry = {
      kind: "assistant",
      id: `history-assistant-${index++}`,
      steps,
      cards,
      text: item.text || "",
      live: false,
      startedAt: item.timestamp,
      durationMs: 0,
      stopReason: item.stopReason || "stop",
      error: item.error || undefined,
      finalized: true,
      metrics,
    };
    entries.push(assistant);
  }

  return { entries, schedules };
}
