import { memo, useEffect, useRef, useState, type ReactNode } from "react";
import type { AssistantEntry } from "../types";
import { Chevron } from "../icons";
import { Markdown } from "./Markdown";
import { ScheduleCard } from "./ScheduleCard";
import {
  MessageActions,
  ProcessGroupHeader,
  RunningStatus,
  StepRows,
  formatRunSummary,
} from "./ProcessParts";

const EMPTY_EDGES = { up: false, down: false };

/** The capped process body with top/bottom fades while it can scroll. */
function ProcessBody({
  children,
  open,
  follow,
}: {
  children: ReactNode;
  open: boolean;
  follow?: boolean;
}) {
  const ref = useRef<HTMLDivElement>(null);
  const [edges, setEdges] = useState(EMPTY_EDGES);

  const measure = () => {
    const node = ref.current;
    if (!node) {
      setEdges(EMPTY_EDGES);
      return;
    }
    const up = node.scrollTop > 1;
    const down = node.scrollTop + node.clientHeight < node.scrollHeight - 1;
    setEdges((current) => (current.up === up && current.down === down ? current : { up, down }));
  };

  useEffect(() => {
    if (!open) return;
    const node = ref.current;
    if (node && follow) node.scrollTop = node.scrollHeight;
    measure();
  }, [open, follow, children]);

  const classes = [
    "process",
    "process-group-body",
    edges.up ? "fade-top" : "",
    edges.down ? "fade-bottom" : "",
  ]
    .filter(Boolean)
    .join(" ");

  return (
    <div ref={ref} className={classes} hidden={!open} onScroll={measure}>
      {children}
    </div>
  );
}

export const AssistantView = memo(function AssistantView({
  entry,
  now,
  latest,
}: {
  entry: AssistantEntry;
  now: number;
  latest?: boolean;
}) {
  const [processOpen, setProcessOpen] = useState(latest ?? true);
  const [groupOpen, setGroupOpen] = useState(true);
  const live = entry.live && !entry.finalized;
  const aborted = entry.stopReason === "aborted";
  const failed =
    !aborted &&
    (entry.stopReason === "error" ||
      Boolean(entry.error && !entry.text.trim()));
  const summary = formatRunSummary(entry.durationMs, entry.stopReason);
  const steps = entry.steps.length;

  // The latest completed turn stays open; sending the next message folds it.
  useEffect(() => {
    if (!latest && !live) setProcessOpen(false);
  }, [latest, live]);

  return (
    <section className={`turn ${live ? "live" : "settled"}`}>
      {!live && steps > 0 ? (
        <button
          type="button"
          className="turn-process"
          data-state={aborted ? "aborted" : failed ? "error" : "done"}
          data-open={processOpen || undefined}
          aria-expanded={processOpen}
          onClick={() => setProcessOpen((value) => !value)}
        >
          <span className="turn-process-label">
            {summary.prefix}
            {summary.duration ? (
              <span className="duration-number">{summary.duration}</span>
            ) : null}
          </span>
          <Chevron className="turn-process-chevron" />
        </button>
      ) : null}

      {steps > 0 ? (
        <div className="process-section" hidden={!live && !processOpen}>
          <ProcessGroupHeader
            steps={entry.steps}
            live={live}
            open={live || groupOpen}
            onToggle={live ? undefined : () => setGroupOpen((value) => !value)}
          />
          <ProcessBody open={live || groupOpen} follow={live}>
            <StepRows steps={entry.steps} />
          </ProcessBody>
        </div>
      ) : null}

      {entry.cards.map((schedule) => (
        <ScheduleCard key={schedule.id} schedule={schedule} tone="created" />
      ))}

      {entry.text.trim() ? (
        <div className="assistant-content">
          <Markdown text={entry.text} streaming={live} />
        </div>
      ) : null}

      {aborted ? (
        <div className="stopped-note">
          <span className="stopped-pill">已停止</span>
        </div>
      ) : null}

      {live ? <RunningStatus startedAt={entry.startedAt} now={now} /> : null}

      {!live && failed ? (
        <div className="turn-error" data-state="error">
          <span className="turn-error-title">本轮运行失败</span>
          <span className="turn-error-message">
            {entry.error || "处理失败"}
          </span>
        </div>
      ) : null}

      {!live && !entry.text.trim() && steps === 0 && !entry.error && !aborted ? (
        <div className="turn-error">本轮没有返回内容。</div>
      ) : null}

      {!live ? (
        <MessageActions
          text={entry.text}
          timestamp={entry.startedAt}
          metrics={entry.metrics}
          latest={latest}
        />
      ) : null}
    </section>
  );
});
