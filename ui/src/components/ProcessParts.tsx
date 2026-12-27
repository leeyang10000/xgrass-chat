import { memo, useCallback, useState } from "react";
import clsx from "clsx";
import type {
  AssistantMetrics,
  InjectStep,
  Step,
  ThinkingStep,
  TodoItem,
  TodoStatus,
  ToolStep,
  WorkspaceDiffHunk,
} from "../types";
import {
  formatDuration,
  iconForTool,
  parseJsonResult,
  resultPreview,
  stripAnsi,
  toolPresentation,
} from "../format";
import { TimestampToggle } from "./TimestampToggle";
import { firstLine, lastLine } from "../reasoning";
import {
  editFilePreview,
  previewPatch,
  writeFilePreview,
} from "../patch-preview";
import { hunkRows } from "../workspace-changes";
import { Chevron, Icon, type IconName } from "../icons";
import { useLocale } from "../lib/locale";
import { usePresentationPolicy } from "../lib/presentation-context";
import { useClipboardCopy } from "../lib/useClipboardCopy";
import type { Translator } from "../locale/translate";
import { EMPTY_METRICS } from "../metrics";
import { useDrainedText, useTailFollow } from "../stream-drain";
import { TurnUsagePanel } from "./TurnUsagePanel";
import {
  groupActivity,
  groupTitle,
  liveGroupTitle,
  liveHeadTitle,
  processCounts,
  runningKind,
  type ProcessKind,
} from "../process-titles";
import { DisclosureRow } from "./DisclosureRow";
import { Markdown } from "./Markdown";
import { TextShimmer } from "./TextShimmer";
import { QuestionResultBody } from "./QuestionResultBody";
import { askUserQuestionView } from "../question";
import css from "./ProcessRow.module.css";

const PROCESS_ICON: Record<ProcessKind, IconName> = {
  thinking: "think",
  read: "read",
  readImage: "read",
  write: "edit",
  edit: "edit",
  present: "list",
  search: "wrench",
  commands: "terminal",
  code: "terminal",
  webSearch: "read",
  webFetch: "read",
  plan: "list",
  subagents: "context",
  context: "context",
  questions: "help",
  tools: "wrench",
};

/** The collapsed thinking preview: the live last line while running. */
function thinkingPreview(step: ThinkingStep): string {
  return (step.running ? lastLine(step.text) : firstLine(step.text))
    .replaceAll("**", "")
    .trim();
}

/**
 * The last line of whatever is running now: thinking text or tool output.
 * Falls back to the tool's args summary before any output has streamed.
 */
function runningPreview(steps: Step[], t: Translator): string {
  for (let index = steps.length - 1; index >= 0; index -= 1) {
    const step = steps[index];
    if (step.kind === "inject" || !step.running) continue;
    if (step.kind === "thinking") {
      return lastLine(step.text).replaceAll("**", "").trim();
    }
    if (step.kind === "tool") {
      const content = stripAnsi(step.content);
      if (parseJsonResult(content) !== undefined) return resultPreview(content);
      const output = lastLine(content).trim();
      if (output !== "" && !/^[{}\[\]]$/.test(output)) return output;
      const preview = resultPreview(content);
      if (preview !== "") return preview;
      return toolPresentation(step.name, step.args, true, step.content, t).summary;
    }
  }
  return "";
}

/**
 * One collapsed-row detail: separator dot plus a masked single-line summary.
 * `drain` spreads streaming deltas over frames and follows the newest text.
 */
function RowSummary({
  children,
  streaming,
  drain = false,
}: {
  children: string;
  streaming?: boolean;
  drain?: boolean;
}) {
  const text = useDrainedText(children, Boolean(streaming) && drain);
  const tail = useTailFollow<HTMLSpanElement>(drain ? text : "");
  return (
    <>
      <span className={css.separator} data-shimmer-decoration aria-hidden="true" />
      <span
        className={css.summary}
        data-streaming={streaming || undefined}
        data-drain={drain || undefined}
        data-overflow={tail.overflowing || undefined}
        ref={drain ? tail.ref : undefined}
      >
        <span className={css.summaryText}>
          <TextShimmer>{text}</TextShimmer>
        </span>
      </span>
    </>
  );
}

const ThinkingRow = memo(
  function ThinkingRow({
    step,
    open,
    onToggle,
  }: {
    step: ThinkingStep;
    open: boolean;
    onToggle: (id: string) => void;
  }) {
    const { t } = useLocale();
    const policy = usePresentationPolicy();
    // Drain the expanded body too: the row's `step.text` stays whole, only the
    // Markdown source grows a frame at a time while the step is running.
    const body = useDrainedText(step.text, step.running, { mode: "pace" });
    const { copied, onCopy } = useClipboardCopy(step.text);
    if (!step.text.trim() && !step.running) return null;
    const summary =
      step.running || policy.settledReasoningPreview ? thinkingPreview(step) : "";
    return (
      <DisclosureRow
        className={css.root}
        rowClassName={clsx(css.row, "process-row")}
        leadingClassName={css.leading}
        titleClassName={css.title}
        icon={<Icon name="think" />}
        title={step.running ? t("process.row.thinking") : t("process.row.thinkingDone")}
        running={step.running}
        state={step.running ? "running" : "done"}
        open={open}
        expandable
        expandOnRowClick
        onToggle={() => onToggle(step.id)}
        collapsedContent={
          summary !== "" ? (
            <RowSummary streaming drain>
              {summary}
            </RowSummary>
          ) : undefined
        }
      >
        <div
          className={css.thinkBody}
          data-text-interaction-source={step.running ? undefined : ""}
        >
          <Markdown text={body} variant="compact" streaming={step.running} />
          <button
            type="button"
            className="action-button think-copy"
            aria-label={copied ? t("common.copied") : t("common.copy")}
            onClick={onCopy}
          >
            <Icon name={copied ? "check" : "copy"} size={13} />
            <span>{copied ? t("common.copied") : t("common.copy")}</span>
          </button>
        </div>
      </DisclosureRow>
    );
  },
  (prev, next) =>
    prev.step.id === next.step.id &&
    prev.open === next.open &&
    prev.step.running === next.step.running &&
    (prev.open
      ? prev.step.text === next.step.text
      : thinkingPreview(prev.step) === thinkingPreview(next.step)),
);

function stringArg(args: Record<string, unknown>, ...keys: string[]): string {
  for (const key of keys) {
    const value = args[key];
    if (typeof value === "string" && value.trim() !== "") return value;
  }
  return "";
}

/** Exact string argument, preserving intentional empty/whitespace content. */
function rawStringArg(args: Record<string, unknown>, ...keys: string[]): string {
  for (const key of keys) {
    const value = args[key];
    if (typeof value === "string") return value;
  }
  return "";
}

/** Unified line-numbered renderer shared by write/edit/apply_patch bodies. */
function ProcessDiff({ hunks }: { hunks: WorkspaceDiffHunk[] }) {
  return (
    <div className="process-diff">
      {hunks.map((hunk, hunkIndex) =>
        /* Keep separate hunks visually separated by a small gap. */
        <div key={hunkIndex} className="process-diff-hunk">
          {hunkRows(hunk).map((row, rowIndex) => (
            <div
              key={rowIndex}
              className={`process-diff-row diff-line diff-${row.kind}`}
            >
              <span className="process-diff-no">{row.oldNo ?? ""}</span>
              <span className="process-diff-no">{row.newNo ?? ""}</span>
              <span className="process-diff-sign">
                {row.kind === "add" ? "+" : row.kind === "del" ? "-" : " "}
              </span>
              <span className="process-diff-text">{row.text || " "}</span>
            </div>
          ))}
        </div>,
      )}
    </div>
  );
}

function normalizeTodoStatus(value: unknown): TodoStatus {
  return value === "in_progress" ||
    value === "completed" ||
    value === "cancelled" ||
    value === "pending"
    ? value
    : "pending";
}

/** The checklist the `todo_write` args carry before the full store answers. */
function argsTodoItems(args: Record<string, unknown>): TodoItem[] {
  const raw = args.todos;
  if (!Array.isArray(raw)) return [];
  return raw
    .filter((entry): entry is Record<string, unknown> => Boolean(entry) && typeof entry === "object")
    .map((entry, index) => ({
      id: typeof entry.id === "string" ? entry.id : String(index),
      content: typeof entry.content === "string" ? entry.content : "",
      status: normalizeTodoStatus(entry.status),
    }));
}

const TODO_MARK: Record<TodoStatus, string> = {
  pending: "○",
  in_progress: "◐",
  completed: "✓",
  cancelled: "×",
};

function TodoChecklist({ items }: { items: TodoItem[] }) {
  const { t } = useLocale();
  if (items.length === 0) return <pre>{t("todo.empty")}</pre>;
  return (
    <ul className="todo-checklist">
      {items.map((item) => (
        <li key={item.id} className="todo-item" data-status={item.status}>
          <span className="todo-mark" aria-hidden="true">
            {TODO_MARK[item.status]}
          </span>
          <span className="todo-content">{item.content}</span>
        </li>
      ))}
    </ul>
  );
}

function SubagentTraceBody({ step }: { step: ToolStep }) {
  const { t } = useLocale();
  const trace = step.subagent;
  if (!trace) return <pre>{step.content}</pre>;
  const running =
    trace.status === "running" ||
    trace.status === "working" ||
    trace.status === "waiting_user";
  return (
    <div className="subagent-trace" data-status={trace.status}>
      <div className="subagent-head">
        <span className="subagent-name">{trace.name}</span>
        <span className="subagent-state" data-running={running || undefined}>
          {trace.status === "waiting_user"
            ? t("task.status.waitingUser")
            : running
              ? t("task.status.working")
              : t("task.status.sleeping")}
        </span>
        {!running && trace.reason ? (
          <span className="subagent-reason">{trace.reason}</span>
        ) : null}
      </div>
      {trace.tools.length > 0 ? (
        <ul className="subagent-tools">
          {trace.tools.map((tool, index) => (
            <li key={`${tool.name}-${index}`} data-done={tool.done || undefined}>
              <span className="subagent-tool-mark" aria-hidden="true">
                {tool.done ? "✓" : "·"}
              </span>
              {tool.name}
            </li>
          ))}
        </ul>
      ) : null}
      {trace.text.trim() ? <pre className="subagent-text">{trace.text}</pre> : null}
    </div>
  );
}

/** A JSON leaf as one line, or a pretty block for nested objects. */
function fieldText(value: unknown): string {
  if (value === null) return "—";
  if (typeof value === "string") return value;
  if (typeof value === "number" || typeof value === "boolean") return String(value);
  return JSON.stringify(value, null, 2);
}

/** A result object/array as key-value rows instead of one raw JSON block. */
function ResultFields({
  value,
  highlight,
}: {
  value: Record<string, unknown> | unknown[];
  highlight?: string;
}) {
  const entries: Array<[string, unknown]> = Array.isArray(value)
    ? value.map((entry, index) => [String(index + 1), entry])
    : Object.entries(value);
  if (highlight) {
    const index = entries.findIndex(([key]) => key === highlight);
    if (index > 0) {
      const [entry] = entries.splice(index, 1);
      entries.unshift(entry);
    }
  }
  if (entries.length === 0) return <pre>{JSON.stringify(value)}</pre>;
  return (
    <dl className="result-fields">
      {entries.map(([key, entry]) => (
        <div
          key={key}
          className="result-field"
          data-primary={key === highlight || undefined}
        >
          <dt>{key}</dt>
          <dd>{fieldText(entry)}</dd>
        </div>
      ))}
    </dl>
  );
}

function ToolBody({ step }: { step: ToolStep }) {
  const { t } = useLocale();
  const name = step.name;
  const path = stringArg(step.args, "path", "file_path", "filePath", "target");
  const patch = stringArg(step.args, "patch", "diff");
  const command = stringArg(step.args, "command", "script");

  if (name === "ask_user_question") {
    const view = askUserQuestionView(step);
    if (view.kind === "result") {
      return <QuestionResultBody result={view.result} />;
    }
    if (step.running) {
      return <div className="tool-caption">{t("question.waiting")}</div>;
    }
  }

  if (name === "todo_write") {
    return <TodoChecklist items={step.todos ?? argsTodoItems(step.args)} />;
  }

  if (
    name === "subagent" ||
    name === "subagent_fork" ||
    name === "dispatch_task" ||
    name === "send_subagent"
  ) {
    return <SubagentTraceBody step={step} />;
  }

  if (name === "date") {
    const parsed = parseJsonResult(step.content);
    if (
      parsed !== null &&
      typeof parsed === "object" &&
      !Array.isArray(parsed)
    ) {
      return (
        <div className="tool-generic date-body">
          <ResultFields
            value={parsed as Record<string, unknown>}
            highlight="local"
          />
        </div>
      );
    }
  }

  if (name === "bash" || name === "powershell" || name === "pwsh") {
    const exitCode = step.details?.exit_code;
    const state = step.running
      ? "running"
      : step.isError || (typeof exitCode === "number" && exitCode !== 0)
        ? "error"
        : "done";
    const status = step.running
      ? t("process.terminal.running")
      : typeof exitCode === "number" && exitCode !== 0
        ? t("process.terminal.exitCode", { code: exitCode })
        : step.isError
          ? t("process.terminal.failed")
          : t("process.terminal.done");
    return (
      <div className="tool-terminal">
        {command ? (
          <pre className="terminal-command">
            <span className="terminal-prompt">$</span> {command}
          </pre>
        ) : null}
        <pre className="terminal-output">{step.content}</pre>
        <span className="terminal-status" data-state={state}>
          {status}
        </span>
      </div>
    );
  }

  if (name === "read") {
    return (
      <div className="tool-file">
        {path ? <div className="tool-path">{path}</div> : null}
        <pre>{step.content}</pre>
      </div>
    );
  }

  if (name === "grep" || name === "glob" || name === "web_search") {
    const query = stringArg(step.args, "pattern", "query", "path", "url");
    return (
      <div className="tool-generic">
        {query ? <div className="tool-caption">{query}</div> : null}
        {step.content || step.running ? <pre>{step.content}</pre> : null}
      </div>
    );
  }

  if (name === "write") {
    const content = rawStringArg(step.args, "content", "text");
    const preview = writeFilePreview(content);
    return (
      <div className="tool-file tool-edit-body">
        {path ? <div className="tool-path">{path}</div> : null}
        {preview.hunks.length > 0 ? (
          <ProcessDiff hunks={preview.hunks} />
        ) : step.running ? (
          <pre>…</pre>
        ) : (
          <div className="tool-caption">{t("diff.unchanged")}</div>
        )}
        {step.isError && step.content ? (
          <pre className="tool-result">{step.content}</pre>
        ) : null}
      </div>
    );
  }

  if (name === "edit") {
    const oldText = rawStringArg(step.args, "old_string", "oldText", "old_str");
    const newText = rawStringArg(
      step.args,
      "new_string",
      "newText",
      "new_text",
      "new_str",
    );
    const preview = editFilePreview(oldText, newText);
    return (
      <div className="tool-file tool-edit-body">
        {path ? <div className="tool-path">{path}</div> : null}
        {preview.hunks.length > 0 ? (
          <ProcessDiff hunks={preview.hunks} />
        ) : patch ? (
          <pre className="tool-diff">{patch}</pre>
        ) : step.running ? (
          <pre>…</pre>
        ) : null}
        {step.isError && step.content ? (
          <pre className="tool-result">{step.content}</pre>
        ) : null}
      </div>
    );
  }

  if (name === "apply_patch") {
    const input = rawStringArg(step.args, "input");
    const preview = previewPatch(input);
    if (preview.files.length > 0) {
      return (
        <div className="tool-file tool-edit-body">
          {preview.files.map((file, index) => (
            <div key={`${file.path}-${index}`} className="tool-edit-file">
              <div className="tool-path">
                {file.moveTo ? `${file.path} → ${file.moveTo}` : file.path}
              </div>
              {file.hunks.length > 0 ? (
                <ProcessDiff hunks={file.hunks} />
              ) : (
                <div className="tool-caption">
                  {file.kind === "delete" ? t("diff.deleted") : t("diff.unchanged")}
                </div>
              )}
            </div>
          ))}
          {step.isError && step.content ? (
            <pre className="tool-result">{step.content}</pre>
          ) : null}
        </div>
      );
    }
    return (
      <div className="tool-file tool-edit-body">
        {input ? (
          <>
            {preview.error ? (
              <div className="tool-caption">{preview.error}</div>
            ) : null}
            <pre className="tool-diff">{input}</pre>
          </>
        ) : step.running ? (
          <pre>…</pre>
        ) : step.content ? (
          <pre>{step.content}</pre>
        ) : null}
        {step.isError && step.content && input ? (
          <pre className="tool-result">{step.content}</pre>
        ) : null}
      </div>
    );
  }

  const parsed = parseJsonResult(step.content);
  const resultValue =
    parsed !== null && typeof parsed === "object"
      ? (parsed as Record<string, unknown> | unknown[])
      : undefined;
  const hasArgs = step.args && Object.keys(step.args).length > 0;
  return (
    <div className="tool-generic">
      {hasArgs ? (
        <>
          <span className="body-label">{t("process.body.args")}</span>
          <pre>{JSON.stringify(step.args, null, 2)}</pre>
        </>
      ) : null}
      {step.content || step.running ? (
        <>
          <span className="body-label">{t("process.body.output")}</span>
          {resultValue ? (
            <ResultFields value={resultValue} />
          ) : (
            <pre>{step.content}</pre>
          )}
        </>
      ) : null}
    </div>
  );
}

const ToolRow = memo(function ToolRow({
  step,
  open,
  onToggle,
}: {
  step: ToolStep;
  open: boolean;
  onToggle: (id: string) => void;
}) {
  const { t } = useLocale();
  const presentation = toolPresentation(
    step.name,
    step.args,
    step.running,
    step.content,
    t,
  );
  const liveOutput = step.running ? runningPreview([step], t) : "";
  const summary = liveOutput || presentation.summary || step.name;
  return (
    <DisclosureRow
      className={css.root}
      rowClassName={clsx(css.row, "process-row")}
      leadingClassName={css.leading}
      titleClassName={css.title}
      icon={<Icon name={iconForTool(step.name)} />}
      title={step.title || presentation.title}
      running={step.running}
      state={step.isError ? "error" : step.running ? "running" : "done"}
      open={open}
      expandable
      expandOnRowClick
      onToggle={() => onToggle(step.id)}
      collapsedContent={
        <RowSummary streaming={step.running}>{summary}</RowSummary>
      }
    >
      <div className="row-body tool-body">
        <ToolBody step={step} />
      </div>
    </DisclosureRow>
  );
});

const InjectRow = memo(function InjectRow({
  step,
  open,
  onToggle,
}: {
  step: InjectStep;
  open: boolean;
  onToggle: (id: string) => void;
}) {
  const { t } = useLocale();
  return (
    <DisclosureRow
      className={css.root}
      rowClassName={clsx(css.row, "process-row")}
      leadingClassName={css.leading}
      titleClassName={css.title}
      icon={<Icon name="context" />}
      title={t("process.row.inject")}
      state="done"
      open={open}
      expandable
      expandOnRowClick
      onToggle={() => onToggle(step.id)}
      collapsedContent={<RowSummary>{step.label || step.producer}</RowSummary>}
    >
      <div className="row-body inject-body">
        <pre>{step.text}</pre>
      </div>
    </DisclosureRow>
  );
});

export function StepRows({ steps }: { steps: Step[] }) {
  const policy = usePresentationPolicy();
  const [openRows, setOpenRows] = useState<Record<string, boolean>>({});
  const toggle = useCallback((id: string) => {
    setOpenRows((current) => ({ ...current, [id]: !current[id] }));
  }, []);
  return (
    <>
      {steps.map((step) => {
        // Checklists and settled answers are useful at rest, so they open by
        // default while still allowing the user to fold them. Verbose also
        // opens every tool row. A still-running question stays collapsed;
        // the live card is the composer overlay.
        const autoOpen =
          step.kind === "tool" &&
          (policy.programCallsOpen ||
            step.name === "todo_write" ||
            (step.name === "ask_user_question" && !step.running));
        const open = openRows[step.id] ?? autoOpen;
        if (step.kind === "thinking") {
          return (
            <ThinkingRow key={step.id} step={step} open={open} onToggle={toggle} />
          );
        }
        if (step.kind === "inject") {
          return <InjectRow key={step.id} step={step} open={open} onToggle={toggle} />;
        }
        return (
          <ToolRow key={step.id} step={step} open={open} onToggle={toggle} />
        );
      })}
    </>
  );
}

/** The inner process-group header: composed title, no step count. */
export function ProcessGroupHeader({
  steps,
  live,
  open,
  onToggle,
}: {
  steps: Step[];
  live: boolean;
  open: boolean;
  onToggle?: () => void;
}) {
  const { t } = useLocale();
  const policy = usePresentationPolicy();
  const activity = groupActivity(steps, live);
  const label = live ? liveHeadTitle(steps, t) : groupTitle(steps, t);
  const counts = processCounts(steps, t);
  const shimmer = live && runningKind(steps) === undefined;
  const preview = live && policy.liveProcessDetail ? runningPreview(steps, t) : "";
  const previewText = useDrainedText(preview, live && preview !== "");
  const tail = useTailFollow<HTMLSpanElement>(previewText);
  return (
    <button
      type="button"
      className="process-group-head"
      data-open={open || undefined}
      data-live={live || undefined}
      aria-expanded={open}
      disabled={!onToggle}
      onClick={onToggle}
    >
      <DisclosureLeading icon={PROCESS_ICON[activity]} />
      <span className="group-label">
        {shimmer ? <TextShimmer active>{label}</TextShimmer> : label}
      </span>
      {counts ? <span className="process-counts">{counts}</span> : null}
      {previewText ? (
        <span
          className={css.groupPreview}
          data-overflow={tail.overflowing || undefined}
          ref={tail.ref}
          aria-hidden="true"
        >
          {previewText}
        </span>
      ) : (
        <span className={css.groupPreviewSpacer} aria-hidden="true" />
      )}
      {onToggle ? <Chevron className="process-group-chevron" /> : null}
    </button>
  );
}

/**
 * The 16px leading box shared by the group head: the activity glyph at rest,
 * replaced by a chevron on hover and while expanded.
 */
function DisclosureLeading({ icon }: { icon: IconName }) {
  return (
    <span className="disclosure-leading" aria-hidden="true">
      <span className="leading-icon">
        <Icon name={icon} />
      </span>
    </span>
  );
}

export function RunningStatus({
  steps,
  startedAt,
  now,
}: {
  steps: Step[];
  startedAt: number;
  now: number;
}) {
  const { t } = useLocale();
  const seconds = Math.max(1, Math.round((now - startedAt) / 1000));
  const title = liveGroupTitle(steps, t);
  return (
    <div className="running-status">
      <span className="running-divider" aria-hidden="true" />
      <div className="running-status-head">
        <span className="running-glyph" aria-hidden="true" />
        <span className="running-status-title">
          <TextShimmer active>
            {t("running.status", { title, seconds })}
          </TextShimmer>
        </span>
      </div>
    </div>
  );
}

export function MessageActions({
  text,
  timestamp,
  metrics,
  durationMs,
  latest,
  now,
}: {
  text: string;
  timestamp?: number;
  metrics?: AssistantMetrics;
  durationMs?: number;
  latest?: boolean;
  now?: number;
}) {
  const { t } = useLocale();
  const { copied, onCopy } = useClipboardCopy(text);
  return (
    <div className={`message-actions ${latest ? "is-latest" : ""}`}>
      {text.trim() ? (
        <button
          type="button"
          className="action-button action-icon"
          aria-label={copied ? t("common.copied") : t("common.copy")}
          title={copied ? t("common.copied") : t("common.copy")}
          onClick={onCopy}
        >
          <Icon name={copied ? "check" : "copy"} size={16} />
        </button>
      ) : null}
      <TimestampToggle value={timestamp} now={now} />
      <TurnUsagePanel metrics={metrics ?? EMPTY_METRICS} durationMs={durationMs} />
    </div>
  );
}

export type { ProcessKind };

/** The settled fold label: stopped/failed replace the elapsed time. */
export function formatRunSummary(
  durationMs: number | undefined,
  stopReason: string | undefined,
  t: Translator,
): { prefix: string; duration?: string } {
  if (stopReason === "aborted") return { prefix: t("run.aborted") };
  if (stopReason === "interrupted") return { prefix: t("run.paused") };
  if (stopReason === "error") return { prefix: t("run.failed") };
  if (durationMs && durationMs > 0) {
    return {
      prefix: t("run.doneWithDuration"),
      duration: formatDuration(durationMs, t),
    };
  }
  return { prefix: t("run.done") };
}
