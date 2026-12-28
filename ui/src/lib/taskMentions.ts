import type { TaskCard, TaskReportCard } from "../types";

/** Compact dispatch/report fields used to highlight a task in the reply. */
export interface TaskMentionRef {
  taskId: number;
  subAgentName: string;
  task: string;
  title?: string;
  status: string;
  subAgentId: number;
  classId?: number;
  className?: string;
  sessionId?: string | null;
}

export type TaskMentionPart =
  | { kind: "text"; value: string }
  | { kind: "task"; task: TaskMentionRef };

/** `任务 #13` / `Task #13`, optional ` · name`, or a bare `#13` that matches a known task. */
const TASK_REF =
  /(?:任务|Task)\s*#(\d+)(?:\s*[·•]\s*[^\s,，。.!！;；:：]+)?|(?<![\w#])#(\d+)\b/gi;

export function taskMentionsFromEntry(entry: {
  taskCards: readonly TaskCard[];
  taskReports: readonly TaskReportCard[];
}): TaskMentionRef[] {
  const byId = new Map<number, TaskMentionRef>();
  for (const card of entry.taskCards) {
    byId.set(card.taskId, {
      taskId: card.taskId,
      subAgentName: card.subAgentName,
      task: card.task,
      title: card.title,
      status: card.status,
      subAgentId: card.subAgentId,
      classId: card.classId,
      className: card.className,
      sessionId: card.sessionId,
    });
  }
  for (const report of entry.taskReports) {
    const previous = byId.get(report.taskId);
    byId.set(report.taskId, {
      taskId: report.taskId,
      subAgentName: report.subAgentName,
      task: report.task || previous?.task || "",
      title: report.shortTitle || previous?.title,
      status: report.status,
      subAgentId: report.subAgentId,
      classId: report.classId ?? previous?.classId,
      className: report.className ?? previous?.className,
      sessionId: report.sessionId ?? previous?.sessionId,
    });
  }
  return Array.from(byId.values());
}

/** Later lists win on the same id so the current turn's card stays authoritative. */
export function mergeTaskMentionRefs(
  ...lists: readonly (readonly TaskMentionRef[])[]
): TaskMentionRef[] {
  const byId = new Map<number, TaskMentionRef>();
  for (const list of lists) {
    for (const task of list) {
      const previous = byId.get(task.taskId);
      byId.set(task.taskId, previous ? { ...previous, ...task } : task);
    }
  }
  return Array.from(byId.values());
}

export function splitTaskMentions(
  text: string,
  tasks: readonly TaskMentionRef[],
): TaskMentionPart[] {
  if (!text || tasks.length === 0) return [{ kind: "text", value: text }];
  const byId = new Map(tasks.map((task) => [task.taskId, task]));
  const parts: TaskMentionPart[] = [];
  let cursor = 0;
  const pattern = new RegExp(TASK_REF.source, TASK_REF.flags);
  let match: RegExpExecArray | null;
  while ((match = pattern.exec(text)) !== null) {
    const id = Number(match[1] || match[2]);
    const task = byId.get(id);
    if (!task) continue;
    if (match.index > cursor) {
      parts.push({ kind: "text", value: text.slice(cursor, match.index) });
    }
    parts.push({ kind: "task", task });
    cursor = match.index + match[0].length;
  }
  if (cursor < text.length) {
    parts.push({ kind: "text", value: text.slice(cursor) });
  }
  return parts.length > 0 ? parts : [{ kind: "text", value: text }];
}

export function mentionedTaskIds(
  text: string,
  tasks: readonly TaskMentionRef[],
): Set<number> {
  const ids = new Set<number>();
  for (const part of splitTaskMentions(text, tasks)) {
    if (part.kind === "task") ids.add(part.task.taskId);
  }
  return ids;
}
