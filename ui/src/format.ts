import type { IconName } from "./icons";
import type { Translator } from "./locale/translate";
import { fileBasename } from "./present.ts";
import {
  editFilePreview,
  patchFileName,
  previewPatch,
  writeFilePreview,
} from "./patch-preview.ts";

export function toDate(value: number | string | null | undefined): Date {
  if (typeof value === "number") return new Date(value);
  const text = String(value || "");
  const numeric = Number(text);
  if (text.trim() !== "" && Number.isFinite(numeric)) return new Date(numeric);
  const parsed = Date.parse(text);
  return new Date(Number.isFinite(parsed) ? parsed : Date.now());
}

export function formatTime(value: number | string | null | undefined): string {
  const date = toDate(value);
  try {
    return new Intl.DateTimeFormat("zh-CN", {
      hour: "2-digit",
      minute: "2-digit",
      hour12: false,
    }).format(date);
  } catch {
    return date.toTimeString().slice(0, 5);
  }
}

export function formatDateTime(value: number | string | null | undefined): string {
  const date = toDate(value);
  try {
    return new Intl.DateTimeFormat("zh-CN", {
      month: "numeric",
      day: "numeric",
      hour: "2-digit",
      minute: "2-digit",
      hour12: false,
    }).format(date);
  } catch {
    return date.toLocaleString();
  }
}

function pad2(value: number): string {
  return String(value).padStart(2, "0");
}

function clockHm(date: Date): string {
  return `${pad2(date.getHours())}:${pad2(date.getMinutes())}`;
}

function clockHms(date: Date): string {
  return `${clockHm(date)}:${pad2(date.getSeconds())}`;
}

function startOfLocalDay(date: Date): Date {
  return new Date(date.getFullYear(), date.getMonth(), date.getDate());
}

const ZH_WEEKDAYS = [
  "星期日",
  "星期一",
  "星期二",
  "星期三",
  "星期四",
  "星期五",
  "星期六",
];

/** Relative wall time: 刚刚 / 今天 14:06 / 昨天 14:06 / 星期X / 日期. */
export function formatRelativeTime(
  value: number | string | null | undefined,
  nowInput: number | Date = Date.now(),
  locale: string = "zh",
): string {
  const date = toDate(value);
  const now = nowInput instanceof Date ? nowInput : new Date(nowInput);
  const en = locale === "en";
  const diff = now.getTime() - date.getTime();
  if (diff < 60_000 && diff >= -15_000) return en ? "Just now" : "刚刚";
  const hm = clockHm(date);
  const dayDiff = Math.round(
    (startOfLocalDay(now).getTime() - startOfLocalDay(date).getTime()) /
      86_400_000,
  );
  if (dayDiff === 0) return en ? `Today ${hm}` : `今天 ${hm}`;
  if (dayDiff === 1) return en ? `Yesterday ${hm}` : `昨天 ${hm}`;
  if (dayDiff > 1 && dayDiff < 7) {
    const weekday = en
      ? date.toLocaleDateString("en-US", { weekday: "long" })
      : ZH_WEEKDAYS[date.getDay()] ?? "";
    return `${weekday} ${hm}`;
  }
  if (date.getFullYear() === now.getFullYear()) {
    return en
      ? `${date.toLocaleDateString("en-US", { month: "short", day: "numeric" })} ${hm}`
      : `${date.getMonth() + 1}月${date.getDate()}日 ${hm}`;
  }
  return en
    ? `${date.getFullYear()}-${pad2(date.getMonth() + 1)}-${pad2(date.getDate())} ${hm}`
    : `${date.getFullYear()}年${date.getMonth() + 1}月${date.getDate()}日 ${hm}`;
}

/** Full date with seconds: 2026年12月27日 14:06:05 */
export function formatExactDateTime(
  value: number | string | null | undefined,
  locale: string = "zh",
): string {
  const date = toDate(value);
  const hms = clockHms(date);
  if (locale === "en") {
    return `${date.getFullYear()}-${pad2(date.getMonth() + 1)}-${pad2(date.getDate())} ${hms}`;
  }
  return `${date.getFullYear()}年${date.getMonth() + 1}月${date.getDate()}日 ${hms}`;
}

export function formatDuration(
  milliseconds: number,
  t: Translator,
): string {
  const seconds = Math.max(1, Math.round(milliseconds / 1000));
  if (seconds < 60) return t("duration.seconds", { seconds });
  const minutes = Math.floor(seconds / 60);
  const rest = seconds % 60;
  return rest
    ? t("duration.minutesSeconds", { minutes, seconds: rest })
    : t("duration.minutes", { minutes });
}

export function shortText(value: unknown, limit = 110): string {
  const text = String(value ?? "")
    .replace(/\r?\n/g, " ")
    .replace(/\s+/g, " ")
    .trim();
  if (!text) return "";
  return text.length > limit ? `${text.slice(0, limit - 1)}…` : text;
}

export function firstLine(value: unknown): string {
  for (const line of String(value ?? "").split(/\r?\n/)) {
    const trimmed = line.trim();
    if (trimmed) return trimmed;
  }
  return "";
}

export function summaryLine(value: unknown): string {
  return shortText(firstLine(String(value ?? "").replace(/\*\*/g, "")));
}

/** Parse a tool result that is JSON, or `undefined` when it is plain text. */
export function parseJsonResult(value: unknown): unknown {
  const text = String(value ?? "").trim();
  if (!text.startsWith("{") && !text.startsWith("[")) return undefined;
  try {
    return JSON.parse(text);
  } catch {
    return undefined;
  }
}

/** Collapse one JSON value into a single readable fragment. */
function previewFragment(value: unknown): string {
  if (typeof value === "string") return value.trim();
  if (typeof value === "number" || typeof value === "boolean") return String(value);
  if (value === null || value === undefined) return "";
  if (Array.isArray(value)) {
    return value.map(previewFragment).filter(Boolean).join(" · ");
  }
  if (typeof value === "object") {
    return Object.values(value as Record<string, unknown>)
      .map(previewFragment)
      .filter(Boolean)
      .join(" · ");
  }
  return "";
}

/** Keys whose value reads best as the one-line result preview. */
const PREVIEW_KEYS = ["local", "text", "title", "id", "query"];

/**
 * The one-line result preview for a collapsed row: known JSON fields first,
 * otherwise the first meaningful line. A bare `{` or `[` never becomes the
 * summary, which is what a raw JSON dump used to show.
 */
export function resultPreview(value: unknown, limit = 110): string {
  const parsed = parseJsonResult(value);
  if (parsed !== undefined && parsed !== null && typeof parsed === "object") {
    if (Array.isArray(parsed)) {
      const joined = parsed
        .slice(0, 3)
        .map(previewFragment)
        .filter(Boolean)
        .join(" · ");
      if (joined !== "") return shortText(joined, limit);
    } else {
      const record = parsed as Record<string, unknown>;
      for (const key of PREVIEW_KEYS) {
        const fragment = previewFragment(record[key]);
        if (fragment !== "") return shortText(fragment, limit);
      }
      const joined = Object.values(record)
        .slice(0, 3)
        .map(previewFragment)
        .filter(Boolean)
        .join(" · ");
      if (joined !== "") return shortText(joined, limit);
    }
  }
  for (const line of String(value ?? "").split(/\r?\n/)) {
    const trimmed = line.trim();
    if (
      trimmed === "" ||
      trimmed === "{" ||
      trimmed === "[" ||
      trimmed === "}" ||
      trimmed === "]"
    ) {
      continue;
    }
    return shortText(trimmed, limit);
  }
  return "";
}

/** `2026-12-12T23:16:00+08:00` + `Saturday` → `2026-12-12 23:16 · Saturday`. */
function dateSummary(value: unknown): string {
  const parsed = parseJsonResult(value);
  if (parsed !== null && typeof parsed === "object" && !Array.isArray(parsed)) {
    const record = parsed as Record<string, unknown>;
    const local = typeof record.local === "string" ? record.local : "";
    const weekday = typeof record.weekday === "string" ? record.weekday : "";
    const time = local === "" ? "" : local.replace("T", " ").slice(0, 16);
    const summary = [time, weekday].filter(Boolean).join(" · ");
    if (summary !== "") return shortText(summary);
  }
  return resultPreview(value);
}

export function stripAnsi(value: string): string {
  return value.replace(/\u001b\[[0-9;?]*[ -/]*[@-~]/g, "");
}

export function clipText(value: unknown, limit: number): string {
  const text = stripAnsi(String(value ?? ""));
  if (text.length <= limit) return text;
  return `…${text.slice(text.length - limit)}`;
}

export function joinText(first: string, second: string): string {
  const left = String(first || "").trim();
  const right = String(second || "").trim();
  if (!left) return right;
  if (!right) return left;
  return `${left}\n\n${right}`;
}

interface Presentation {
  title: string;
  summary: string;
}

/** Whether a `send_subagent` call interrupts the task instead of delivering. */
export function sendSubagentInterrupt(
  args: Record<string, unknown> | undefined,
  resultText: string,
): boolean {
  const value = args || {};
  const parsed = parseJsonResult(resultText);
  return (
    value.action === "interrupt" ||
    (parsed !== null &&
      typeof parsed === "object" &&
      !Array.isArray(parsed) &&
      Boolean((parsed as Record<string, unknown>).interrupted))
  );
}

/** Pick the live or settled title key for one tool. */
function toolTitle(running: boolean, key: string, t: Translator): string {
  return t(running ? `${key}.running` : key);
}

/** First string-valued field among `keys`, allowing an intentional empty string. */
function stringField(value: Record<string, unknown>, ...keys: string[]): string {
  for (const key of keys) {
    if (typeof value[key] === "string") return value[key] as string;
  }
  return "";
}

export function toolPresentation(
  name: string,
  args: Record<string, unknown> | undefined,
  running: boolean,
  resultText: string,
  t: Translator,
): Presentation {
  const value = args || {};
  const path = value.path || value.file_path || value.filePath || value.target;
  switch (name) {
    case "bash":
    case "powershell":
    case "pwsh": {
      const description = value.description || firstLine(value.command || value.script);
      return {
        title: toolTitle(running, "tool.command", t),
        summary: shortText(description),
      };
    }
    case "read":
      return { title: toolTitle(running, "tool.read", t), summary: shortText(path) };
    case "read_image":
      return { title: toolTitle(running, "tool.readImage", t), summary: shortText(path) };
    case "grep":
    case "glob":
      return {
        title: toolTitle(running, "tool.search", t),
        summary: shortText(value.pattern || value.query || path),
      };
    case "web_fetch":
      return {
        title: toolTitle(running, "tool.webFetch", t),
        summary: shortText(value.url || value.uri || resultPreview(resultText)),
      };
    case "web_search":
      return {
        title: toolTitle(running, "tool.webSearch", t),
        summary: shortText(value.query || resultPreview(resultText)),
      };
    case "write": {
      const name = typeof path === "string" ? fileBasename(path) : "";
      const content = stringField(value, "content", "text");
      const preview = writeFilePreview(content);
      const counts = `+${preview.added}`;
      if (!name) {
        return {
          title: toolTitle(running, "tool.write", t),
          summary:
            shortText(preview.firstChange) ||
            (content ? counts : running ? "…" : ""),
        };
      }
      if (running) {
        return {
          title: t("tool.writeFile.running", { name }),
          summary:
            shortText(preview.firstChange) ||
            (content ? counts : "…"),
        };
      }
      return {
        title: t("tool.writeFile", { name, added: preview.added }),
        summary: shortText(preview.firstChange) || counts,
      };
    }
    case "edit": {
      const name = typeof path === "string" ? fileBasename(path) : "";
      const hasEditArgs =
        "old_string" in value ||
        "new_string" in value ||
        "oldText" in value ||
        "newText" in value ||
        "new_text" in value;
      const oldText = stringField(value, "old_string", "oldText", "old_str");
      const newText = stringField(
        value,
        "new_string",
        "newText",
        "new_text",
        "new_str",
      );
      const preview = hasEditArgs ? editFilePreview(oldText, newText) : null;
      const counts = preview ? `+${preview.added} −${preview.deleted}` : "";
      if (!name) {
        return {
          title: toolTitle(running, "tool.edit", t),
          summary: preview ? shortText(preview.firstChange) || counts : "",
        };
      }
      if (running) {
        return {
          title: t("tool.editFile.running", { name }),
          summary: preview ? shortText(preview.firstChange) || counts : "…",
        };
      }
      return {
        title: t("tool.editFile", {
          name,
          added: preview?.added ?? 0,
          deleted: preview?.deleted ?? 0,
        }),
        summary: preview ? shortText(preview.firstChange) || counts : shortText(path),
      };
    }
    case "apply_patch": {
      const input = stringField(value, "input");
      if (!input.trim()) {
        return {
          title: toolTitle(running, "tool.edit", t),
          summary: running ? "…" : t("diff.none"),
        };
      }
      const preview = previewPatch(input);
      const count = preview.files.length;
      if (count === 1) {
        const file = preview.files[0];
        const name = patchFileName(file);
        const counts = `+${file.added} −${file.deleted}`;
        return {
          title: running
            ? t("tool.editFile.running", { name })
            : t("tool.editFile", {
                name,
                added: file.added,
                deleted: file.deleted,
              }),
          summary: shortText(file.firstChange) || counts,
        };
      }
      if (count > 1) {
        return {
          title: t(running ? "tool.patchFiles.running" : "tool.patchFiles", {
            count,
          }),
          summary: `+${preview.added} −${preview.deleted}`,
        };
      }
      return {
        title: toolTitle(running, "tool.edit", t),
        summary: preview.error
          ? shortText(preview.error)
          : shortText(resultPreview(resultText)) || t("diff.none"),
      };
    }
    case "present": {
      const files = Array.isArray(value.files) ? value.files : [];
      const names = files
        .map((file) =>
          file && typeof file === "object"
            ? (file as { path?: unknown }).path
            : undefined,
        )
        .filter((name): name is string => typeof name === "string" && name !== "")
        .map(fileBasename);
      return {
        title: toolTitle(running, "tool.present", t),
        summary: shortText(names.join(", ") || resultPreview(resultText)),
      };
    }
    case "ask_user_question": {
      const questions = Array.isArray(value.questions) ? value.questions : [];
      const first = questions[0] as
        | { question?: unknown; header?: unknown }
        | undefined;
      const summary =
        typeof first?.question === "string"
          ? first.question
          : typeof first?.header === "string"
            ? first.header
            : resultPreview(resultText);
      return { title: t("tool.question"), summary: shortText(summary) };
    }
    case "schedule_create":
      return {
        title: toolTitle(running, "tool.scheduleCreate", t),
        summary: shortText(value.title || resultPreview(resultText)),
      };
    case "schedule_list":
      return {
        title: toolTitle(running, "tool.scheduleList", t),
        summary: running
          ? "…"
          : shortText(resultPreview(resultText) || t("tool.scheduleEmpty")),
      };
    case "schedule_view":
      return {
        title: toolTitle(running, "tool.scheduleList", t),
        summary: shortText(value.id || resultPreview(resultText)),
      };
    case "schedule_edit":
      return {
        title: toolTitle(running, "tool.scheduleEdit", t),
        summary: shortText(value.title || value.id || resultPreview(resultText)),
      };
    case "mcp_list":
      return {
        title: toolTitle(running, "tool.mcpList", t),
        summary: shortText(value.server || value.url || t("tool.mcpConfigured")),
      };
    case "mcp_call": {
      const target = [value.server, value.tool].filter(Boolean).join(" / ");
      return {
        title: toolTitle(running, "tool.mcpCall", t),
        summary: shortText(target || value.tool || resultPreview(resultText)),
      };
    }
    case "mcp_resource":
      return {
        title: toolTitle(running, "tool.mcpResource", t),
        summary: shortText(value.uri || value.server || value.action || resultPreview(resultText)),
      };
    case "skill":
      return {
        title: t(running ? "tool.skill.running" : "tool.skill", {
          name: String(value.name || ""),
        }),
        summary: shortText(resultPreview(resultText) || value.name),
      };
    case "date":
      return {
        title: toolTitle(running, "tool.date", t),
        summary: dateSummary(resultText) || (running ? "…" : ""),
      };
    case "memory": {
      const action = typeof value.action === "string" ? value.action : "";
      const summary = [action, resultPreview(resultText)]
        .filter(Boolean)
        .join(" · ");
      return {
        title: toolTitle(running, "tool.memory", t),
        summary: shortText(summary) || (running ? "…" : ""),
      };
    }
    case "agent_class":
      return {
        title: toolTitle(running, "tool.agentClass", t),
        summary: shortText(
          value.name ||
            value.description ||
            (typeof value.action === "string" ? value.action : "") ||
            resultPreview(resultText),
        ),
      };
    case "sub_agent":
      return {
        title: toolTitle(running, "tool.subAgent", t),
        summary: shortText(
          value.name ||
            (typeof value.action === "string" ? value.action : "") ||
            resultPreview(resultText),
        ),
      };
    case "dispatch_task":
      return {
        title: toolTitle(running, "tool.dispatchTask", t),
        summary: shortText(
          value.title || value.task || value.message || resultPreview(resultText),
        ),
      };
    case "send_subagent": {
      const interrupting = sendSubagentInterrupt(value, resultText);
      return {
        title: toolTitle(
          running,
          interrupting ? "tool.interruptTask" : "tool.sendSubagent",
          t,
        ),
        summary: shortText(
          value.message || value.task || resultPreview(resultText),
        ),
      };
    }
    default: {
      if (name.startsWith("mcp__")) {
        const raw = name.slice("mcp__".length);
        const split = raw.indexOf("__");
        const server = split === -1 ? raw : raw.slice(0, split);
        const tool = split === -1 ? "" : raw.slice(split + 2);
        const target = [server, tool].filter(Boolean).join("/");
        return {
          title: t(running ? "tool.mcpDirect.running" : "tool.mcpDirect", {
            target,
          }),
          summary: shortText(resultPreview(resultText)),
        };
      }
      return {
        title: t(running ? "tool.named.running" : "tool.named", { name }),
        summary:
          resultPreview(resultText) ||
          shortText(
            value.description ||
              value.query ||
              value.id ||
              value.action ||
              value.text,
          ) ||
          name,
      };
    }
  }
}

export function iconForTool(name: string): IconName {
  switch (name) {
    case "bash":
    case "powershell":
    case "pwsh":
      return "terminal";
    case "read":
    case "read_image":
    case "web_fetch":
    case "web_search":
      return "read";
    case "grep":
    case "glob":
      return "wrench";
    case "write":
    case "edit":
    case "apply_patch":
      return "edit";
    case "present":
      return "list";
    case "ask_user_question":
      return "help";
    case "schedule_create":
    case "schedule_edit":
    case "date":
      return "clock";
    case "schedule_list":
    case "schedule_view":
    case "mcp_list":
    case "memory":
    case "skill":
      return "list";
    case "mcp_resource":
      return "read";
    case "agent_class":
    case "sub_agent":
    case "dispatch_task":
    case "send_subagent":
      return "context";
    default:
      return "wrench";
  }
}
