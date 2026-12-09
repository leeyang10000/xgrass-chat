import type { IconName } from "./icons";
import type { Translator } from "./locale/translate";
import { fileBasename } from "./present";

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

/** Pick the live or settled title key for one tool. */
function toolTitle(running: boolean, key: string, t: Translator): string {
  return t(running ? `${key}.running` : key);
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
        summary: shortText(value.url || value.uri || firstLine(resultText)),
      };
    case "web_search":
      return {
        title: toolTitle(running, "tool.webSearch", t),
        summary: shortText(value.query || firstLine(resultText)),
      };
    case "write":
      return { title: toolTitle(running, "tool.write", t), summary: shortText(path) };
    case "edit":
      return { title: toolTitle(running, "tool.edit", t), summary: shortText(path) };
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
        summary: shortText(names.join(", ") || firstLine(resultText)),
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
            : firstLine(resultText);
      return { title: t("tool.question"), summary: shortText(summary) };
    }
    case "schedule_create":
      return {
        title: toolTitle(running, "tool.scheduleCreate", t),
        summary: shortText(value.title || firstLine(resultText)),
      };
    case "schedule_list":
      return {
        title: toolTitle(running, "tool.scheduleList", t),
        summary: running
          ? "…"
          : shortText(firstLine(resultText) || t("tool.scheduleEmpty")),
      };
    case "schedule_view":
      return {
        title: toolTitle(running, "tool.scheduleList", t),
        summary: shortText(value.id || firstLine(resultText)),
      };
    case "schedule_edit":
      return {
        title: toolTitle(running, "tool.scheduleEdit", t),
        summary: shortText(value.title || value.id || firstLine(resultText)),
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
        summary: shortText(target || value.tool || firstLine(resultText)),
      };
    }
    case "mcp_resource":
      return {
        title: toolTitle(running, "tool.mcpResource", t),
        summary: shortText(value.uri || value.server || value.action || firstLine(resultText)),
      };
    case "skill":
      return {
        title: t(running ? "tool.skill.running" : "tool.skill", {
          name: String(value.name || ""),
        }),
        summary: shortText(firstLine(resultText) || value.name),
      };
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
          summary: shortText(firstLine(resultText)),
        };
      }
      return {
        title: toolTitle(running, "tool.default", t),
        summary:
          shortText(
            value.description || value.query || value.id || firstLine(resultText),
          ) || name,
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
      return "edit";
    case "present":
      return "list";
    case "ask_user_question":
      return "help";
    case "schedule_create":
    case "schedule_edit":
      return "clock";
    case "schedule_list":
    case "schedule_view":
    case "mcp_list":
      return "list";
    case "mcp_resource":
      return "read";
    case "skill":
      return "list";
    default:
      return "wrench";
  }
}
