import { useState } from "react";
import type { AssistantEntry } from "../types";
import { Chevron } from "../icons";
import { Markdown } from "./Markdown";
import { ScheduleCard } from "./ScheduleCard";
import {
  MessageActions,
  RunningStatus,
  StepRows,
  formatRunSummary,
} from "./ProcessParts";

export function AssistantView({
  entry,
  now,
  toast,
}: {
  entry: AssistantEntry;
  now: number;
  toast: (message: string) => void;
}) {
  const [processOpen, setProcessOpen] = useState(true);
  const live = entry.live && !entry.finalized;
  const failed =
    entry.stopReason === "error" ||
    entry.stopReason === "aborted" ||
    Boolean(entry.error && !entry.text.trim());
  const summary = formatRunSummary(entry.durationMs, failed);
  const steps = entry.steps.length;

  return (
    <section className={`turn ${live ? "live" : "settled"}`}>
      {!live && steps > 0 ? (
        <div className="turn-summary" data-state={failed ? "error" : "done"}>
          <span className="summary-dot" />
          <span className="summary-text">{summary}</span>
        </div>
      ) : null}

      {!live && steps > 0 ? (
        <button
          type="button"
          className="process-group-head"
          aria-expanded={processOpen}
          onClick={() => setProcessOpen((value) => !value)}
        >
          <Chevron />
          <span className="group-label">已调用工具</span>
          <span className="group-count">{steps} 步</span>
        </button>
      ) : null}

      {steps > 0 ? (
        <div
          className={`process ${!live ? "process-group-body" : ""}`}
          hidden={!live && !processOpen}
        >
          <StepRows steps={entry.steps} />
        </div>
      ) : null}

      {entry.cards.map((schedule) => (
        <ScheduleCard key={schedule.id} schedule={schedule} tone="created" />
      ))}

      {entry.text.trim() ? (
        <div className="assistant-content">
          <Markdown text={entry.text} />
        </div>
      ) : null}

      {live ? <RunningStatus startedAt={entry.startedAt} now={now} /> : null}

      {!live && entry.error && (!entry.text.trim() || entry.stopReason === "error") ? (
        <div className="turn-error">{entry.error}</div>
      ) : null}

      {!live && !entry.text.trim() && steps === 0 && !entry.error ? (
        <div className="turn-error">本轮没有返回内容。</div>
      ) : null}

      {!live ? (
        <MessageActions
          text={entry.text}
          timestamp={entry.startedAt}
          toast={toast}
        />
      ) : null}
    </section>
  );
}
