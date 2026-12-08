import { memo, useCallback, useState } from "react";
import type {
  AssistantMetrics,
  InjectStep,
  Step,
  ThinkingStep,
  ToolStep,
} from "../types";
import {
  formatDuration,
  formatTime,
  iconForTool,
  toolPresentation,
} from "../format";
import { firstLine, latestCompletedParagraphFirstLine } from "../reasoning";
import { Icon, type IconName } from "../icons";
import { copyText } from "../clipboard";
import { hasMetrics, metricParts } from "../metrics";
import {
  groupActivity,
  groupTitle,
  liveGroupTitle,
  runningKind,
  type ProcessKind,
} from "../process-titles";
import { DisclosureRow } from "./DisclosureRow";
import { Markdown } from "./Markdown";
import { TextShimmer } from "./TextShimmer";
import css from "./ProcessRow.module.css";

const PROCESS_ICON: Record<ProcessKind, IconName> = {
  thinking: "think",
  read: "read",
  write: "edit",
  edit: "edit",
  commands: "terminal",
  context: "context",
  questions: "help",
  tools: "wrench",
};

/** The collapsed thinking preview: completed paragraph first line while running. */
function thinkingPreview(step: ThinkingStep): string {
  return (
    step.running
      ? latestCompletedParagraphFirstLine(step.text)
      : firstLine(step.text)
  )
    .replaceAll("**", "")
    .trim();
}

/** One collapsed-row detail: separator dot plus a masked single-line summary. */
function RowSummary({ children, streaming }: { children: string; streaming?: boolean }) {
  return (
    <>
      <span className={css.separator} data-shimmer-decoration aria-hidden="true" />
      <span className={css.summary} data-streaming={streaming || undefined}>
        <span className={css.summaryText}>
          <TextShimmer>{children}</TextShimmer>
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
    if (!step.text.trim() && !step.running) return null;
    const summary = thinkingPreview(step);
    return (
      <DisclosureRow
        className={css.root}
        rowClassName={css.row}
        leadingClassName={css.leading}
        titleClassName={css.title}
        icon={<Icon name="think" />}
        title="思考"
        running={step.running}
        state={step.running ? "running" : "done"}
        open={open}
        expandable
        expandOnRowClick
        onToggle={() => onToggle(step.id)}
        collapsedContent={summary !== "" ? <RowSummary streaming={step.running}>{summary}</RowSummary> : undefined}
      >
        <div className={css.thinkBody} data-text-interaction-source>
          <Markdown text={step.text} variant="compact" streaming={step.running} />
          <button
            type="button"
            className="action-button think-copy"
            onClick={() => void copyText(step.text)}
          >
            <Icon name="copy" size={13} />
            <span>复制</span>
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

function DiffBody({ text }: { text: string }) {
  return (
    <pre className="tool-diff">
      {text.split("\n").map((line, index) => {
        const kind =
          line.startsWith("+++") || line.startsWith("---")
            ? "meta"
            : line.startsWith("+")
              ? "add"
              : line.startsWith("-")
                ? "del"
                : line.startsWith("@@")
                  ? "hunk"
                  : "context";
        return (
          <span key={index} className={`diff-line diff-${kind}`}>
            {line || " "}
          </span>
        );
      })}
    </pre>
  );
}

function ToolBody({ step }: { step: ToolStep }) {
  const name = step.name;
  const path = stringArg(step.args, "path", "file_path", "filePath", "target");
  const patch = stringArg(step.args, "patch", "diff");
  const command = stringArg(step.args, "command", "script");

  if (name === "bash" || name === "powershell" || name === "pwsh") {
    const exitCode = step.details?.exit_code;
    const state = step.running
      ? "running"
      : step.isError || (typeof exitCode === "number" && exitCode !== 0)
        ? "error"
        : "done";
    const status = step.running
      ? "执行中…"
      : typeof exitCode === "number" && exitCode !== 0
        ? `退出码 ${exitCode}`
        : step.isError
          ? "指令失败"
          : "已完成";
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

  if (name === "write" || name === "edit") {
    const content = stringArg(step.args, "content", "text", "newText", "new_string");
    return (
      <div className="tool-file">
        {path ? <div className="tool-path">{path}</div> : null}
        {patch ? (
          <DiffBody text={patch} />
        ) : (
          <>
            {content ? (
              <pre>{content}</pre>
            ) : (
              <>
                <span className="body-label">参数</span>
                <pre>{JSON.stringify(step.args, null, 2)}</pre>
              </>
            )}
            {step.content ? (
              <>
                <span className="body-label">输出</span>
                <pre>{step.content}</pre>
              </>
            ) : null}
            {!content && !step.content && step.running ? <pre>…</pre> : null}
          </>
        )}
      </div>
    );
  }

  const hasArgs = step.args && Object.keys(step.args).length > 0;
  return (
    <div className="tool-generic">
      {hasArgs ? (
        <>
          <span className="body-label">参数</span>
          <pre>{JSON.stringify(step.args, null, 2)}</pre>
        </>
      ) : null}
      {step.content || step.running ? (
        <>
          <span className="body-label">输出</span>
          <pre>{step.content}</pre>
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
  const presentation = toolPresentation(step.name, step.args, step.running, step.content);
  return (
    <DisclosureRow
      className={css.root}
      rowClassName={css.row}
      leadingClassName={css.leading}
      titleClassName={css.title}
      icon={<Icon name={iconForTool(step.name)} />}
      title={presentation.title}
      running={step.running}
      state={step.isError ? "error" : step.running ? "running" : "done"}
      open={open}
      expandable
      expandOnRowClick
      onToggle={() => onToggle(step.id)}
      collapsedContent={
        <RowSummary streaming={step.running}>
          {presentation.summary || step.name}
        </RowSummary>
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
  return (
    <DisclosureRow
      className={css.root}
      rowClassName={css.row}
      leadingClassName={css.leading}
      titleClassName={css.title}
      icon={<Icon name="context" />}
      title="上下文注入"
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
  const [openRows, setOpenRows] = useState<Record<string, boolean>>({});
  const toggle = useCallback((id: string) => {
    setOpenRows((current) => ({ ...current, [id]: !current[id] }));
  }, []);
  return (
    <>
      {steps.map((step) => {
        const open = openRows[step.id] === true;
        if (step.kind === "thinking") {
          return (
            <ThinkingRow key={step.id} step={step} open={open} onToggle={toggle} />
          );
        }
        if (step.kind === "inject") {
          return <InjectRow key={step.id} step={step} open={open} onToggle={toggle} />;
        }
        return <ToolRow key={step.id} step={step} open={open} onToggle={toggle} />;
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
  const activity = groupActivity(steps, live);
  const label = live ? liveGroupTitle(steps) : groupTitle(steps);
  const shimmer = live && runningKind(steps) === undefined;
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
      <DisclosureLeading icon={PROCESS_ICON[activity]} expandable={Boolean(onToggle)} />
      <span className="group-label">
        {shimmer ? <TextShimmer active>{label}</TextShimmer> : label}
      </span>
    </button>
  );
}

/**
 * The 16px leading box shared by the group head: the activity glyph at rest,
 * replaced by a chevron on hover and while expanded.
 */
function DisclosureLeading({
  icon,
  expandable = true,
}: {
  icon: IconName;
  expandable?: boolean;
}) {
  return (
    <span className="disclosure-leading" aria-hidden="true">
      <span className="leading-icon">
        <Icon name={icon} />
      </span>
      {expandable ? (
        <span className="leading-chevron">
          <ChevronIcon />
        </span>
      ) : null}
    </span>
  );
}

function ChevronIcon() {
  return <Icon name="chevron" size={12} />;
}

export function RunningStatus({ startedAt, now }: { startedAt: number; now: number }) {
  const seconds = Math.max(1, Math.round((now - startedAt) / 1000));
  return (
    <div className="running-status">
      <span className="running-divider" aria-hidden="true" />
      <span className="running-glyph" aria-hidden="true" />
      <TextShimmer active>正在处理，用时 {seconds}秒 ···</TextShimmer>
    </div>
  );
}

export function MessageActions({
  text,
  timestamp,
  metrics,
  latest,
}: {
  text: string;
  timestamp?: number;
  metrics?: AssistantMetrics;
  latest?: boolean;
}) {
  const [metricsOpen, setMetricsOpen] = useState(false);
  const parts = metrics ? metricParts(metrics) : [];
  const showMetrics = hasMetrics(metrics);
  return (
    <>
      <div
        className={`message-actions ${metricsOpen ? "pinned" : ""} ${latest ? "is-latest" : ""}`}
      >
        {text.trim() ? (
          <button
            type="button"
            className="action-button action-icon"
            aria-label="复制"
            title="复制"
            onClick={() => void copyText(text)}
          >
            <Icon name="copy" size={16} />
          </button>
        ) : null}
        {timestamp ? <span className="action-time">{formatTime(timestamp)}</span> : null}
        {showMetrics ? (
          <button
            type="button"
            className="action-button"
            aria-expanded={metricsOpen}
            onClick={() => setMetricsOpen((value) => !value)}
          >
            <span>{metricsOpen ? "收起指标" : "查看指标"}</span>
          </button>
        ) : null}
      </div>
      {showMetrics && metricsOpen ? (
        <div className="metrics-row">
          <span className="metrics-bar" aria-hidden="true">
            |
          </span>
          {parts.join(" · ")}
        </div>
      ) : null}
    </>
  );
}

export type { ProcessKind };

/** The settled fold label: stopped/failed replace the elapsed time. */
export function formatRunSummary(
  durationMs: number | undefined,
  stopReason: string | undefined,
): { prefix: string; duration?: string } {
  if (stopReason === "aborted") return { prefix: "已停止" };
  if (stopReason === "error") return { prefix: "处理失败" };
  if (durationMs && durationMs > 0) {
    return { prefix: "已完成，用时 ", duration: formatDuration(durationMs) };
  }
  return { prefix: "已完成" };
}
