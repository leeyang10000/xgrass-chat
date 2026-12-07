import { useState } from "react";
import type { Step, ThinkingStep, ToolStep } from "../types";
import {
  formatDuration,
  formatTime,
  iconForTool,
  summaryLine,
  toolPresentation,
} from "../format";
import { Chevron, Icon } from "../icons";
import { copyText } from "../clipboard";

function RowLeading({ icon, running }: { icon: Parameters<typeof Icon>[0]["name"]; running: boolean }) {
  return (
    <span className="row-leading">
      <span className={`done-glyph ${running ? "is-running" : ""}`}>
        <Icon name={icon} />
      </span>
    </span>
  );
}

function ThinkingRow({ step }: { step: ThinkingStep }) {
  const [open, setOpen] = useState(false);
  if (!step.text.trim() && !step.running) return null;
  const summary = summaryLine(step.text) || (step.running ? "正在思考…" : "思考完成");
  return (
    <>
      <button
        type="button"
        className="process-row process-thinking"
        data-state={step.running ? "running" : "done"}
        aria-expanded={open}
        onClick={() => setOpen((value) => !value)}
      >
        <RowLeading icon="think" running={step.running} />
        <span className="row-title">思考</span>
        <span className="row-sep">·</span>
        <span className={`row-summary ${step.running ? "shimmer-text" : ""}`}>{summary}</span>
        <Chevron />
      </button>
      <div className="row-body think-body" hidden={!open}>
        {step.text}
      </div>
    </>
  );
}

function ToolRow({ step }: { step: ToolStep }) {
  const [open, setOpen] = useState(false);
  const presentation = toolPresentation(step.name, step.args, step.running, step.content);
  const hasArgs = step.args && Object.keys(step.args).length > 0;
  return (
    <>
      <button
        type="button"
        className="process-row process-tool"
        data-tool={step.name}
        data-state={step.isError ? "error" : step.running ? "running" : "done"}
        aria-expanded={open}
        onClick={() => setOpen((value) => !value)}
      >
        <RowLeading icon={iconForTool(step.name)} running={step.running} />
        <span className="row-title">{presentation.title}</span>
        <span className="row-sep">·</span>
        <span className="row-summary">{presentation.summary || step.name}</span>
        <Chevron />
      </button>
      <div className="row-body" hidden={!open}>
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
    </>
  );
}

export function StepRows({ steps }: { steps: Step[] }) {
  return (
    <>
      {steps.map((step) =>
        step.kind === "thinking" ? (
          <ThinkingRow key={step.id} step={step} />
        ) : (
          <ToolRow key={step.id} step={step} />
        ),
      )}
    </>
  );
}

export function RunningStatus({ startedAt, now }: { startedAt: number; now: number }) {
  const seconds = Math.max(1, Math.round((now - startedAt) / 1000));
  return (
    <div className="running-status">
      <span className="running-divider" aria-hidden="true" />
      <span className="run-spark" aria-hidden="true" />
      <span className="shimmer-text">深度求索中，用时 {seconds}秒 ···</span>
    </div>
  );
}

export function MessageActions({
  text,
  timestamp,
  failed,
  toast,
}: {
  text: string;
  timestamp?: number;
  failed?: boolean;
  toast: (message: string) => void;
}) {
  return (
    <div className="message-actions">
      {timestamp ? <span className="action-time">{formatTime(timestamp)}</span> : null}
      {text.trim() ? (
        <button
          type="button"
          className="action-button"
          onClick={() => void copyText(text, toast)}
        >
          <Icon name="copy" size={13} />
          <span>复制</span>
        </button>
      ) : null}
      {failed ? <span className="action-time">失败</span> : null}
    </div>
  );
}

export function formatRunSummary(durationMs: number | undefined, failed: boolean): string {
  if (failed) return "处理失败";
  if (durationMs && durationMs > 0) return `已完成，用时 ${formatDuration(durationMs)}`;
  return "已完成";
}
