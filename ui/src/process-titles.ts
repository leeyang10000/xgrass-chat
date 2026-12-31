/**
 * Process-group titles and counts, mirroring the harness `step-process.ts`
 * vocabulary. Titles are composed from dictionary keys so the caller supplies
 * the active translator; a group is titled by the kinds of work it contains,
 * not by a step count.
 */
import { parseJsonResult, resultPreview, stripAnsi, toolPresentation } from "./format.ts";
import type { Translator } from "./locale/translate.ts";
import { firstLine, lastLine } from "./reasoning.ts";
import type { ProcessCountBuckets, Step, ThinkingStep, ToolStep } from "./types";

export type ProcessKind =
  | "thinking"
  | "read"
  | "readImage"
  | "write"
  | "edit"
  | "present"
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

/** The completed-work dictionary key for one kind. */
const DONE: Record<ProcessKind, string> = {
  thinking: "process.done.thinking",
  read: "process.done.read",
  readImage: "process.done.readImage",
  write: "process.done.write",
  edit: "process.done.edit",
  present: "process.done.present",
  search: "process.done.search",
  commands: "process.done.commands",
  code: "process.done.code",
  webSearch: "process.done.webSearch",
  webFetch: "process.done.webFetch",
  plan: "process.done.plan",
  subagents: "process.done.subagents",
  context: "process.done.context",
  questions: "process.done.questions",
  tools: "process.done.tools",
};

/** The in-flight dictionary key for one kind. */
const LIVE: Record<ProcessKind, string> = {
  thinking: "process.live.thinking",
  read: "process.live.read",
  readImage: "process.live.readImage",
  write: "process.live.write",
  edit: "process.live.edit",
  present: "process.live.present",
  search: "process.live.search",
  commands: "process.live.commands",
  code: "process.live.code",
  webSearch: "process.live.webSearch",
  webFetch: "process.live.webFetch",
  plan: "process.live.plan",
  subagents: "process.live.subagents",
  context: "process.live.context",
  questions: "process.live.questions",
  tools: "process.live.tools",
};

/** Ranked display order when kinds have the same count. */
const ORDER: ProcessKind[] = [
  "commands",
  "edit",
  "write",
  "present",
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
  if (name === "present") return "present";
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
  if (
    name === "subagent" ||
    name.startsWith("subagent_") ||
    name === "agent_class" ||
    name === "sub_agent" ||
    name === "dispatch_task" ||
    name === "send_subagent"
  ) {
    return "subagents";
  }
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

/**
 * `已读取文件并写入文件`: drop the shared `已` from the second Chinese verb.
 * English titles lowercase the second clause instead.
 */
function continuation(label: string): string {
  if (label.startsWith("已")) return label.slice(1);
  return label.charAt(0).toLowerCase() + label.slice(1);
}

function joinTwo(first: string, second: string, t: Translator): string {
  return t("process.join", { first, second: continuation(second) });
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

/**
 * The label for one settled kind. The generic `tools` bucket reads as the
 * tool's own human title when every such step is the same tool, so a lone
 * `date` becomes 获取时间 instead of 已调用工具.
 */
function doneLabel(kind: ProcessKind, steps: Step[], t: Translator): string {
  if (kind !== "tools") return t(DONE[kind]);
  const tools = steps.filter(
    (step): step is ToolStep =>
      step.kind === "tool" && processKind(step) === "tools",
  );
  const names = new Set(tools.map((step) => step.name));
  if (names.size !== 1) return t(DONE.tools);
  const step = tools[0];
  if (!step) return t(DONE.tools);
  return (
    step.title || toolPresentation(step.name, step.args, false, step.content, t).title
  );
}

/** The settled group title, composed from its first three kinds. */
export function groupTitle(steps: Step[], t: Translator): string {
  const counts = rankedKinds(steps);
  const labels = counts
    .slice(0, 3)
    .map(({ kind }) => doneLabel(kind, steps, t));
  const first = labels[0];
  if (first === undefined) return t(DONE.thinking);
  const second = labels[1];
  if (second === undefined) return first;
  if (labels.length === 2) return joinTwo(first, second, t);
  const title = [first, ...labels.slice(1).map(continuation)].join(
    t("process.listSeparator"),
  );
  return counts.length > 3 ? t("process.more", { title }) : title;
}

/**
 * The live group title, mirroring the harness `thinkingTitle`: the running
 * tool's verb; otherwise the completed work plus the next step, or the analysis
 * phrase before any non-context work. Analysis and context never title live
 * work, as in the harness, where reasoning is not a counted kind.
 */
export function liveGroupTitle(steps: Step[], t: Translator): string {
  const running = runningKind(steps);
  if (running !== undefined) return t(LIVE[running]);
  const work = steps.filter((step) => {
    const kind = processKind(step);
    return kind !== "thinking" && kind !== "context";
  });
  const first = rankedKinds(work)[0];
  if (first === undefined) return t(LIVE.thinking);
  return t("process.live.next", { title: groupTitle(work, t) });
}

/**
 * The live group-head title: the running tool's short verb, otherwise the next
 * step. Before any non-context work it still reads as analysis; a pending
 * question keeps saying 等待你的操作 via `runningKind`.
 */
export function liveHeadTitle(steps: Step[], t: Translator): string {
  const running = runningKind(steps);
  if (running !== undefined) return t(LIVE[running]);
  const work = steps.filter((step) => {
    const kind = processKind(step);
    return kind !== "thinking" && kind !== "context";
  });
  if (work.length === 0) return t(LIVE.thinking);
  return t("process.live.nextStep");
}

export function thinkingPreview(step: ThinkingStep): string {
  return (step.running ? lastLine(step.text) : firstLine(step.text))
    .replaceAll("**", "")
    .trim();
}

export function runningPreview(steps: Step[], t: Translator, includeTools = true): string {
  for (let index = steps.length - 1; index >= 0; index -= 1) {
    const step = steps[index];
    if (step.kind === "inject" || !step.running) continue;
    if (step.kind === "thinking") return thinkingPreview(step);
    if (!includeTools) return "";
    const content = stripAnsi(step.content);
    if (parseJsonResult(content) !== undefined) return resultPreview(content);
    const output = lastLine(content).trim();
    if (output !== "" && !/^[{}\[\]]$/.test(output)) return output;
    const preview = resultPreview(content);
    if (preview !== "") return preview;
    return toolPresentation(step.name, step.args, true, step.content, t).summary;
  }
  return "";
}

/** The icon-relevant activity for a live or settled header. */
export function groupActivity(steps: Step[], live: boolean): ProcessKind {
  if (live) return runningKind(steps) ?? "thinking";
  return rankedKinds(steps)[0]?.kind ?? "thinking";
}

/** The five buckets shown after the status line; zero buckets are omitted. */
export type CountBucket = "commands" | "edits" | "thoughts" | "reads" | "tools";

// `context` is an injected note, not a tool step, so it has no bucket.
const COUNT_BUCKET: Record<ProcessKind, CountBucket | null> = {
  thinking: "thoughts",
  read: "reads",
  readImage: "reads",
  write: "edits",
  edit: "edits",
  present: "tools",
  search: "tools",
  commands: "commands",
  code: "tools",
  webSearch: "tools",
  webFetch: "tools",
  plan: "tools",
  subagents: "tools",
  context: null,
  questions: "tools",
  tools: "tools",
};

const COUNT_ORDER: CountBucket[] = [
  "commands",
  "edits",
  "thoughts",
  "reads",
  "tools",
];

/** Format stored overlay buckets the same way live steps are counted. */
export function formatCountBuckets(
  buckets: ProcessCountBuckets | undefined,
  t: Translator,
): string {
  if (!buckets) return "";
  const parts = COUNT_ORDER.filter((bucket) => (buckets[bucket] ?? 0) > 0).map(
    (bucket) => t(`counts.${bucket}`, { count: buckets[bucket] ?? 0 }),
  );
  if (parts.length === 0) return "";
  return `${t("counts.prefix")} ${parts.join(t("counts.separator"))}`;
}

/** Per-bucket step counts in display order, skipping empty buckets. */
export function processCounts(
  steps: Step[],
  t: Translator,
): string {
  const counts: ProcessCountBuckets = {};
  for (const step of steps) {
    const bucket = COUNT_BUCKET[processKind(step)];
    if (bucket === null) continue;
    counts[bucket] = (counts[bucket] ?? 0) + 1;
  }
  return formatCountBuckets(counts, t);
}
