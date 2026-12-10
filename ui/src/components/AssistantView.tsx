import {
  Fragment,
  memo,
  useCallback,
  useEffect,
  useRef,
  useState,
  type ReactNode,
} from "react";
import type { AssistantEntry, Citation, ProcessBlock } from "../types";
import { Chevron } from "../icons";
import { useLocale } from "../lib/locale";
import { processCounts } from "../process-titles";
import { useDrainedText } from "../stream-drain";
import { assistantSteps, assistantText } from "../turns";
import { hasCitationMarks, stripCitationLinks } from "../citations";
import { CitationFooter } from "./CitationChip";
import { Markdown } from "./Markdown";
import { QuestionResultCard } from "./QuestionResultCard";
import { ScheduleCard } from "./ScheduleCard";
import { PlanFileCard } from "./PlanFileCard";
import { PresentedFiles } from "./PresentedFiles";
import {
  MessageActions,
  ProcessGroupHeader,
  RunningStatus,
  StepRows,
  formatRunSummary,
} from "./ProcessParts";

const EMPTY_EDGES = { up: false, down: false };

/**
 * One reply block. While it is the live tail, only the drained prefix reaches
 * Markdown so a burst of deltas grows a few characters per frame instead of
 * landing whole. The ledger still holds the full `text` for copy and usage.
 */
function ReplyMarkdown({
  text,
  streaming,
  citations,
}: {
  text: string;
  streaming: boolean;
  citations: readonly Citation[];
}) {
  const shown = useDrainedText(text, streaming, { mode: "pace" });
  return <Markdown text={shown} streaming={streaming} citations={citations} />;
}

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
  const [groupOpen, setGroupOpen] = useState<Record<string, boolean>>({});
  const live = entry.live && !entry.finalized;
  const aborted = entry.stopReason === "aborted";
  const text = assistantText(entry);
  const failed =
    !aborted &&
    (entry.stopReason === "error" ||
      Boolean(entry.error && !text.trim()));
  const summary = formatRunSummary(entry.durationMs, entry.stopReason, t);
  const steps = assistantSteps(entry);
  const stepCount = steps.length;
  const counts = stepCount > 0 ? processCounts(steps, t) : "";
  // Empty process groups (a thinking row that was dropped) and blank text
  // blocks should not consume a block position in the interleaved layout.
  const blocks = entry.blocks.filter((block) =>
    block.kind === "text" ? block.text.trim() !== "" : block.steps.length > 0,
  );
  const lastProcessIndex = blocks.reduce(
    (last, block, index) => (block.kind === "process" ? index : last),
    -1,
  );
  // One alignment row per card kind: schedules stay left, plan files stretch
  // across the column like a DSH file row, and answered questions sit right
  // with the user bubbles.
  const cards = (
    <>
      {entry.cards.length > 0 ? (
        <div className="card-row card-row-start">
          {entry.cards.map((schedule) => (
            <ScheduleCard key={schedule.id} schedule={schedule} tone="created" />
          ))}
        </div>
      ) : null}
      {entry.planCards.length > 0 ? (
        <div className="card-row card-row-stretch">
          {entry.planCards.map((plan) => (
            <PlanFileCard key={plan.id} card={plan} />
          ))}
        </div>
      ) : null}
      {entry.questions.length > 0 ? (
        <div className="card-row card-row-end">
          {entry.questions.map((result) => (
            <QuestionResultCard key={result.id} result={result} />
          ))}
        </div>
      ) : null}
    </>
  );

  // The latest completed turn stays open; sending the next message folds it.
  useEffect(() => {
    if (!latest && !live) setProcessOpen(false);
  }, [latest, live]);

  const renderProcess = (block: ProcessBlock, index: number) => {
    // During streaming every group keeps its head: earlier ones read as
    // settled, the current one stays live. Once folded, the group right under
    // "已完成" drops its head; groups behind a reply keep it to say what ran.
    const showHeader = live || index > 0;
    // The headless settled group is the one directly under "已完成", so its
    // body is exactly what that row expands and folds.
    const open = showHeader
      ? (groupOpen[block.id] ?? (live ? false : true))
      : processOpen;
    const toggle = () =>
      setGroupOpen((current) => ({ ...current, [block.id]: !open }));
    return (
      <Fragment key={block.id}>
        {live || processOpen ? (
          <div className="process-section">
            {showHeader ? (
              <ProcessGroupHeader
                steps={block.steps}
                live={live && index === lastProcessIndex}
                open={open}
                onToggle={toggle}
              />
            ) : null}
            <ProcessBody open={open} follow={live && open}>
              <StepRows steps={block.steps} />
            </ProcessBody>
          </div>
        ) : null}
        {index === lastProcessIndex ? cards : null}
      </Fragment>
    );
  };

  return (
    <section className={`turn ${live ? "live" : "settled"}`}>
      {!live && stepCount > 0 ? (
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

      {blocks.map((block, index) =>
        block.kind === "process" ? (
          renderProcess(block, index)
        ) : (
          <div key={block.id} className="assistant-content">
            <ReplyMarkdown
              text={block.text}
              streaming={live && index === blocks.length - 1}
              citations={entry.citations}
            />
          </div>
        ),
      )}

      {!live && entry.citations.length > 0 && !hasCitationMarks(text) ? (
        <div className="assistant-content">
          <CitationFooter citations={entry.citations} />
        </div>
      ) : null}

      {lastProcessIndex === -1 ? cards : null}

      {entry.presented.length > 0 ? (
        <div className="card-row card-row-stretch">
          <PresentedFiles files={entry.presented} />
        </div>
      ) : null}

      {aborted ? (
        <div className="stopped-note">
          <span className="stopped-pill">{t("run.aborted")}</span>
        </div>
      ) : null}

      {live ? (
        <RunningStatus steps={steps} startedAt={entry.startedAt} now={now} />
      ) : null}

      {!live && failed ? (
        <div className="turn-error" data-state="error">
          <span className="turn-error-title">{t("turn.failedTitle")}</span>
          <span className="turn-error-message">
            {entry.error || t("turn.failedFallback")}
          </span>
        </div>
      ) : null}

      {!live && !text.trim() && stepCount === 0 && !entry.error && !aborted ? (
        <div className="turn-error">{t("turn.empty")}</div>
      ) : null}

      {!live ? (
        <MessageActions
          text={stripCitationLinks(text)}
          timestamp={entry.startedAt}
          metrics={entry.metrics}
          durationMs={entry.durationMs}
          latest={latest}
        />
      ) : null}
    </section>
  );
});
