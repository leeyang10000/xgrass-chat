/**
 * Chinese process-group titles, mirroring the harness `step-process.ts`
 * vocabulary. A group is titled by the kinds of work it contains, not by a
 * step count.
 */
import type { Step } from "./types";

export type ProcessKind =
  | "thinking"
  | "read"
  | "write"
  | "edit"
  | "commands"
  | "context"
  | "questions"
  | "tools";

/** The completed-work verb for one kind. */
const DONE: Record<ProcessKind, string> = {
  thinking: "已完成分析",
  read: "已读取文件",
  write: "已写入文件",
  edit: "修改了文件",
  commands: "执行了命令",
  context: "已注入上下文",
  questions: "向用户提出了问题",
  tools: "已调用工具",
};

/** The in-flight verb for one kind. */
const LIVE: Record<ProcessKind, string> = {
  thinking: "正在分析请求",
  read: "正在读取文件",
  write: "正在写入文件",
  edit: "正在修改文件",
  commands: "正在运行命令",
  context: "正在注入上下文",
  questions: "等待你的操作",
  tools: "正在调用工具",
};

/** Ranked display order when kinds have the same count. */
const ORDER: ProcessKind[] = [
  "commands",
  "edit",
  "write",
  "read",
  "questions",
  "tools",
  "context",
  "thinking",
];

export function processKind(step: Step): ProcessKind {
  if (step.kind === "thinking") return "thinking";
  if (step.kind === "inject") return "context";
  switch (step.name) {
    case "bash":
    case "powershell":
    case "pwsh":
      return "commands";
    case "read":
      return "read";
    case "write":
      return "write";
    case "edit":
      return "edit";
    case "ask_user_question":
      return "questions";
    case "schedule_create":
    case "schedule_edit":
    case "schedule_list":
    case "schedule_view":
    case "mcp_list":
    case "mcp_call":
    case "mcp_resource":
      return "tools";
    default:
      return "tools";
  }
}

/** The kind of the tool that is currently running, if any. A pending question
 * wins over peers so the group head keeps saying 等待你的操作. */
export function runningKind(steps: Step[]): ProcessKind | undefined {
  let last: ProcessKind | undefined;
  for (let index = steps.length - 1; index >= 0; index -= 1) {
    const step = steps[index];
    if (step.kind !== "tool" || !step.running) continue;
    const kind = processKind(step);
    if (kind === "questions") return kind;
    if (last === undefined) last = kind;
  }
  return last;
}

/** `已读取文件并写入文件`: drop the shared `已` from the second verb. */
function continuation(label: string): string {
  return label.startsWith("已") ? label.slice(1) : label;
}

function joinTwo(first: string, second: string): string {
  return `${first}并${continuation(second)}`;
}

function rankedKinds(steps: Step[]): { kind: ProcessKind; count: number }[] {
  const counts = new Map<ProcessKind, number>();
  for (const step of steps) {
    const kind = processKind(step);
    counts.set(kind, (counts.get(kind) ?? 0) + 1);
  }
  return [...counts.entries()]
    .map(([kind, count]) => ({ kind, count }))
    .sort(
      (left, right) =>
        right.count - left.count ||
        ORDER.indexOf(left.kind) - ORDER.indexOf(right.kind),
    );
}

/** The settled group title, composed from its first three kinds. */
export function groupTitle(steps: Step[]): string {
  const counts = rankedKinds(steps);
  const labels = counts.slice(0, 3).map(({ kind }) => DONE[kind]);
  const first = labels[0];
  if (first === undefined) return DONE.thinking;
  const second = labels[1];
  if (second === undefined) return first;
  if (labels.length === 2) return joinTwo(first, second);
  const title = [first, ...labels.slice(1).map(continuation)].join("，");
  return counts.length > 3 ? `${title}等` : title;
}

/**
 * The live group title: the running tool's verb; otherwise the analysis
 * phrase (the harness also treats a context-only tail as "analyzing").
 */
export function liveGroupTitle(steps: Step[]): string {
  const running = runningKind(steps);
  if (running !== undefined) return LIVE[running];
  return LIVE.thinking;
}

/** The icon-relevant activity for a live or settled header. */
export function groupActivity(steps: Step[], live: boolean): ProcessKind {
  if (live) return runningKind(steps) ?? "thinking";
  return rankedKinds(steps)[0]?.kind ?? "thinking";
}
