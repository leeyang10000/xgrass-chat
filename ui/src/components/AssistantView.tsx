import {
  memo,
  useCallback,
  useEffect,
  useRef,
  useState,
  type ReactNode,
} from "react";
import type { AssistantEntry } from "../types";
import { Chevron } from "../icons";
import { useLocale } from "../lib/locale";
import { processCounts } from "../process-titles";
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
  const innerRef = useRef<HTMLDivElement>(null);
  const [edges, setEdges] = useState(EMPTY_EDGES);
  const followRef = useRef(follow);
  const frameRef = useRef<number | null>(null);

  const measure = useCallback(() => {
    const node = ref.current;
    if (!node) {
      setEdges(EMPTY_EDGES);
      return;
    }
    const up = node.scrollTop > 1;
    const down = node.scrollTop + node.clientHeight < node.scrollHeight - 1;
    setEdges((current) => (current.up === up && current.down === down ? current : { up, down }));
  }, []);

  // Follow through one rAF at a time: content growth resizes the inner column
  // (ResizeObserver) and the callback writes scrollTop only when this body is
  // still following, so a stream chunk never measures the DOM per token.
  const schedule = useCallback(() => {
    if (frameRef.current !== null) return;
    frameRef.current = window.requestAnimationFrame(() => {
      frameRef.current = null;
      const node = ref.current;
      if (node && followRef.current) node.scrollTop = node.scrollHeight;
      measure();
    });
  }, [measure]);

  useEffect(() => {
    followRef.current = follow;
    if (follow && open) schedule();
  }, [follow, open, schedule]);

  useEffect(() => {
    if (!open) return;
    schedule();
    const inner = innerRef.current;
    if (!inner || typeof ResizeObserver === "undefined") return;
    const observer = new ResizeObserver(schedule);
    observer.observe(inner);
    return () => {
      observer.disconnect();
      if (frameRef.current !== null) {
        window.cancelAnimationFrame(frameRef.current);
        frameRef.current = null;
      }
    };
  }, [open, schedule]);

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
      <div ref={innerRef} className="process-group-body-inner">
        {children}
      </div>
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
  const { t } = useLocale();
  const [processOpen, setProcessOpen] = useState(latest ?? true);
  const [groupOpen, setGroupOpen] = useState(false);
  const live = entry.live && !entry.finalized;
  const aborted = entry.stopReason === "aborted";
  const failed =
    !aborted &&
    (entry.stopReason === "error" ||
      Boolean(entry.error && !entry.text.trim()));
  const summary = formatRunSummary(entry.durationMs, entry.stopReason, t);
  const steps = entry.steps.length;
  const counts = steps > 0 ? processCounts(entry.steps, t) : "";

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
          {counts ? <span className="process-counts">{counts}</span> : null}
          <Chevron className="turn-process-chevron" />
        </button>
      ) : null}

      {steps > 0 ? (
        <div className="process-section" hidden={!live && !processOpen}>
          {live ? (
            <ProcessGroupHeader
              steps={entry.steps}
              live
              open={groupOpen}
              onToggle={() => setGroupOpen((value) => !value)}
            />
          ) : null}
          <ProcessBody
            open={live ? groupOpen : processOpen}
            follow={live && groupOpen}
          >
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
          <span className="stopped-pill">{t("run.aborted")}</span>
        </div>
      ) : null}

      {live ? (
        <RunningStatus steps={entry.steps} startedAt={entry.startedAt} now={now} />
      ) : null}

      {!live && failed ? (
        <div className="turn-error" data-state="error">
          <span className="turn-error-title">{t("turn.failedTitle")}</span>
          <span className="turn-error-message">
            {entry.error || t("turn.failedFallback")}
          </span>
        </div>
      ) : null}

      {!live && !entry.text.trim() && steps === 0 && !entry.error && !aborted ? (
        <div className="turn-error">{t("turn.empty")}</div>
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
