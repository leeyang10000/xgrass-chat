/**
 * Chinese process-group titles, mirroring the harness `step-process.ts`
 * vocabulary. A group is titled by the kinds of work it contains, not by a
 * step count.
 */
import type { Step } from "./types";

export type ProcessKind =
  | "thinking"
  | "read"
  | "readImage"
  | "write"
  | "edit"
  | "search"
  | "commands"
  | "code"
  | "webSearch"
  | "webFetch"
  | "plan"
  | "subagents"
  | "context"
  | "questions"
  | "tools";

/** The completed-work verb for one kind. */
const DONE: Record<ProcessKind, string> = {
  thinking: "已完成分析",
  read: "已读取文件",
  readImage: "已读取图片",
  write: "已写入文件",
  edit: "修改了文件",
  search: "已搜索代码",
  commands: "执行了命令",
  code: "运行了代码",
  webSearch: "已搜索网页",
  webFetch: "已访问网页",
  plan: "更新了计划",
  subagents: "已协调子智能体",
  context: "已注入上下文",
  questions: "向用户提出了问题",
  tools: "已调用工具",
};

/** The in-flight verb for one kind. */
const LIVE: Record<ProcessKind, string> = {
  thinking: "正在分析请求",
  read: "正在读取文件",
  readImage: "正在读取图片",
  write: "正在写入文件",
  edit: "正在修改文件",
  search: "正在搜索代码",
  commands: "正在运行命令",
  code: "正在运行代码",
  webSearch: "正在搜索网页",
  webFetch: "正在访问网页",
  plan: "正在更新计划",
  subagents: "正在协调子智能体",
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
  "readImage",
  "search",
  "webFetch",
  "webSearch",
  "code",
  "plan",
  "subagents",
  "questions",
  "tools",
  "context",
  "thinking",
];

export function processKind(step: Step): ProcessKind {
  if (step.kind === "thinking") return "thinking";
  if (step.kind === "inject") return "context";
  const name = step.name;
  if (name === "read") return "read";
  if (name === "read_image") return "readImage";
  if (name === "grep" || name === "glob" || name.endsWith("_inspect")) return "search";
  if (name === "write") return "write";
  if (name === "edit" || name === "apply_patch") return "edit";
  if (
    name === "bash" ||
    name === "powershell" ||
    name === "pwsh" ||
    name === "exec_command" ||
    name === "write_stdin" ||
    name.startsWith("terminal_")
  ) {
    return "commands";
  }
  if (name === "run_code" || name === "cua_run_code") return "code";
  if (name === "web_search") return "webSearch";
  if (name === "web_fetch") return "webFetch";
  if (name === "subagent" || name.startsWith("subagent_")) return "subagents";
  if (
    name === "todo_write" ||
    name === "create_goal" ||
    name === "update_goal" ||
    name === "get_goal"
  ) {
    return "plan";
  }
  if (name === "ask_user_question" || name === "request_user_input") return "questions";
  return "tools";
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
 * The live group title, mirroring the harness `thinkingTitle`: the running
 * tool's verb; otherwise the completed work plus the next step, or the analysis
 * phrase before any non-context work. Analysis and context never title live
 * work, as in the harness, where reasoning is not a counted kind.
 */
export function liveGroupTitle(steps: Step[]): string {
  const running = runningKind(steps);
  if (running !== undefined) return LIVE[running];
  const work = steps.filter((step) => {
    const kind = processKind(step);
    return kind !== "thinking" && kind !== "context";
  });
  const first = rankedKinds(work)[0];
  if (first === undefined) return LIVE.thinking;
  return `${groupTitle(work)}，正在思考下一步`;
}

/** The icon-relevant activity for a live or settled header. */
export function groupActivity(steps: Step[], live: boolean): ProcessKind {
  if (live) return runningKind(steps) ?? "thinking";
  return rankedKinds(steps)[0]?.kind ?? "thinking";
}
