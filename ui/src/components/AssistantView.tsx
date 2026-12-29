import {
  Fragment,
  memo,
  useCallback,
  useEffect,
  useRef,
  useState,
  type ReactNode,
} from "react";
import type {
  AssistantEntry,
  Citation,
  ProcessBlock,
  TaskCard,
  TurnBlock,
} from "../types";
import { Chevron } from "../icons";
import { useLocale } from "../lib/locale";
import { usePresentationPolicy } from "../lib/presentation-context";
import { formatCountBuckets, processCounts } from "../process-titles";
import { useDrainedText } from "../stream-drain";
import { assistantSteps, assistantText } from "../turns";
import { mergeCitations, stripCitationLinks } from "../citations";
import {
  mergeTaskMentionRefs,
  taskMentionsFromEntry,
  type TaskMentionRef,
} from "../lib/taskMentions";
import { Markdown } from "./Markdown";
import { ScheduleCard } from "./ScheduleCard";
import { PlanFileCard } from "./PlanFileCard";
import { presentedPathsMatch } from "../present";
import { PresentedFiles } from "./PresentedFiles";
import { ChangedFiles } from "./ChangedFiles";
import { TaskMentionHost } from "./TaskMentionHost";
import { TurnTaskHeaders } from "./TurnTaskHeader";
import { AppMessageCard } from "./AppMessageCard";
import {
  MessageActions,
  ProcessGroupHeader,
  RunningStatus,
  StepRows,
  formatRunSummary,
} from "./ProcessParts";

const EMPTY_EDGES = { up: false, down: false };

/**
 * Text that ran between process groups belongs in the preceding group when
 * the policy hides non-final replies. The last text block stays outside as
 * the answer.
 */
function textsOwnedByProcess(
  blocks: readonly TurnBlock[],
  processIndex: number,
  lastTextIndex: number,
  foldNonFinal: boolean,
): number[] {
  if (!foldNonFinal) return [];
  const owned: number[] = [];
  for (let index = processIndex + 1; index < blocks.length; index += 1) {
    const block = blocks[index];
    if (block.kind === "process") break;
    if (block.kind !== "text") continue;
    if (index === lastTextIndex) break;
    owned.push(index);
  }
  return owned;
}

/**
 * One reply block. While it is the live tail, only the drained prefix reaches
 * Markdown so a burst of deltas grows a few characters per frame instead of
 * landing whole. The ledger still holds the full `text` for copy and usage.
 */
function ReplyMarkdown({
  text,
  streaming,
  citations,
  tasks,
}: {
  text: string;
  streaming: boolean;
  citations: readonly Citation[];
  tasks: readonly TaskMentionRef[];
}) {
  const shown = useDrainedText(text, streaming, { mode: "pace" });
  return (
    <Markdown
      text={shown}
      streaming={streaming}
      citations={citations}
      tasks={tasks}
      textInteractionSource={!streaming}
    />
  );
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
  const pinningRef = useRef(false);
  const pinClearRef = useRef<number | null>(null);
  const lastTopRef = useRef(0);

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

  const pin = useCallback(() => {
    const node = ref.current;
    if (!node) return;
    pinningRef.current = true;
    node.scrollTop = node.scrollHeight;
    lastTopRef.current = node.scrollTop;
    if (pinClearRef.current === null) {
      pinClearRef.current = window.requestAnimationFrame(() => {
        pinClearRef.current = null;
        pinningRef.current = false;
      });
    }
  }, []);

  // Follow through one rAF at a time: content growth resizes the inner column
  // (ResizeObserver) and the callback writes scrollTop only when this body is
  // still following, so a stream chunk never measures the DOM per token.
  const schedule = useCallback(() => {
    if (frameRef.current !== null) return;
    frameRef.current = window.requestAnimationFrame(() => {
      frameRef.current = null;
      if (followRef.current) pin();
      measure();
    });
  }, [measure, pin]);

  useEffect(() => {
    followRef.current = follow;
    if (follow && open) schedule();
  }, [follow, open, schedule]);

  useEffect(() => {
    if (!open) return;
    schedule();
    const inner = innerRef.current;
    if (!inner || typeof ResizeObserver === "undefined") return;
    const observer = new ResizeObserver(() => {
      if (followRef.current) pin();
      measure();
    });
    observer.observe(inner);
    return () => {
      observer.disconnect();
      if (frameRef.current !== null) {
        window.cancelAnimationFrame(frameRef.current);
        frameRef.current = null;
      }
      if (pinClearRef.current !== null) {
        window.cancelAnimationFrame(pinClearRef.current);
        pinClearRef.current = null;
      }
    };
  }, [open, schedule, pin, measure]);

  const handleScroll = () => {
    const node = ref.current;
    if (!node) return;
    if (pinningRef.current) {
      pinningRef.current = false;
      return;
    }
    const distance = node.scrollHeight - node.scrollTop - node.clientHeight;
    const previousTop = lastTopRef.current;
    lastTopRef.current = node.scrollTop;
    if (distance <= 4) {
      if (follow) followRef.current = true;
    } else if (node.scrollTop < previousTop) {
      followRef.current = false;
    }
    measure();
  };

  const classes = [
    "process",
    "process-group-body",
    edges.up ? "fade-top" : "",
    edges.down ? "fade-bottom" : "",
  ]
    .filter(Boolean)
    .join(" ");

  return (
    <div ref={ref} className={classes} hidden={!open} onScroll={handleScroll}>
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
  history,
  sessionCitations,
  onOpenApp,
  apps,
  onRevealProcess,
  sessionTasks,
}: {
  entry: AssistantEntry;
  now: number;
  latest?: boolean;
  history?: boolean;
  /** Fallback catalogue when this round's own sources were gathered earlier. */
  sessionCitations?: readonly Citation[];
  /** App-level open flow used by app message cards. */
  onOpenApp?: (key: string) => Promise<void>;
  /** Loaded app list; app message cards read logo revisions from it. */
  apps?: readonly { key: string; logo?: string | null }[];
  /** Overlay: load tool bodies for this row when the process header expands. */
  onRevealProcess?: (entry: AssistantEntry) => Promise<void>;
  /** Conversation-wide task cards so later replies can still chip `任务 #id`. */
  sessionTasks?: readonly TaskCard[];
}) {
  const { t } = useLocale();
  const policy = usePresentationPolicy();
  const [processOpen, setProcessOpen] = useState(() => {
    if (!policy.foldCompletedTurns) return true;
    const liveNow = entry.live && !entry.finalized;
    // Live turns keep the current group outside this fold; earlier groups
    // start collapsed behind "已完成" like the lead transcript.
    if (liveNow) return false;
    if (policy.collapseTiming === "completion") return false;
    return latest ?? true;
  });
  const [groupOpen, setGroupOpen] = useState<Record<string, boolean>>({});
  const [processLoading, setProcessLoading] = useState(false);
  const live = entry.live && !entry.finalized;
  const wasLive = useRef(live);
  const aborted = entry.stopReason === "aborted";
  const interrupted = entry.stopReason === "interrupted";
  const text = assistantText(entry);
  const citations =
    sessionCitations && sessionCitations.length > 0
      ? mergeCitations([...sessionCitations], entry.citations)
      : entry.citations;
  const copyText = [
    text,
    ...entry.taskReports.map((report) =>
      [report.title?.trim(), report.summary.trim()].filter(Boolean).join("\n\n"),
    ),
    [entry.workerSummary?.title?.trim(), entry.workerSummary?.summary.trim()]
      .filter(Boolean)
      .join("\n\n"),
  ]
    .filter((value) => value.trim())
    .join("\n\n");
  const workerSummaryFiles = (entry.workerSummary?.files ?? []).filter(
    (file) =>
      !entry.presented.some((presented) =>
        presentedPathsMatch(presented.path, file.path),
      ),
  );
  const failed =
    !aborted &&
    !interrupted &&
    (entry.stopReason === "error" ||
      Boolean(entry.error && !text.trim()));
  const summary = formatRunSummary(entry.durationMs, entry.stopReason, t);
  const steps = assistantSteps(entry);
  const stepCount = steps.length;
  const counts =
    stepCount > 0
      ? processCounts(steps, t)
      : formatCountBuckets(entry.processCounts, t);
  // Empty process groups (a thinking row that was dropped) and blank text
  // blocks should not consume a block position in the interleaved layout.
  const blocks = entry.blocks.filter((block) =>
    block.kind === "text" ? block.text.trim() !== "" : block.steps.length > 0,
  );
  const lastProcessIndex = blocks.reduce(
    (last, block, index) => (block.kind === "process" ? index : last),
    -1,
  );
  const earlierSteps = live
    ? blocks.flatMap((block, index) =>
        block.kind === "process" && index < lastProcessIndex ? block.steps : [],
      )
    : [];
  const earlierCounts =
    earlierSteps.length > 0 ? processCounts(earlierSteps, t) : "";
  const showProcessBar = live
    ? earlierSteps.length > 0
    : stepCount > 0 || Boolean(counts) || Boolean(entry.processPending);
  const lastTextIndex = blocks.reduce(
    (last, block, index) => (block.kind === "text" ? index : last),
    -1,
  );
  const grouped = policy.stepGrouping !== "none";
  const defaultGroupOpen =
    policy.stepGrouping === "none"
      ? true
      : policy.stepGrouping === "collapsed"
        ? false
        : !live;
  // Verbose never folds; every other mode folds once the process row is closed.
  const folded = policy.foldCompletedTurns && !live && !processOpen;
  const foldNonFinal = policy.foldedReplies === "final";
  const finalReplyOnly = folded && foldNonFinal;
  const processOwnedText = new Set<number>();
  if (foldNonFinal) {
    for (let index = 0; index < blocks.length; index += 1) {
      if (blocks[index].kind !== "process") continue;
      for (const owned of textsOwnedByProcess(
        blocks,
        index,
        lastTextIndex,
        true,
      )) {
        processOwnedText.add(owned);
      }
    }
  }
  // One alignment row per card kind: schedules stay left, plan files stretch
  // across the column like a DSH file row, and answered questions already live
  // inside their `ask_user_question` process step. Task cards are highlighted
  // inline in the reply instead of painting a separate row.
  const taskMentions = mergeTaskMentionRefs(
    taskMentionsFromEntry({
      taskCards: sessionTasks ?? [],
      taskReports: [],
    }),
    taskMentionsFromEntry(entry),
  );
  const headerTasks = mergeTaskMentionRefs(
    taskMentionsFromEntry({
      taskCards: sessionTasks ?? [],
      taskReports: [],
    }),
    taskMentionsFromEntry({
      taskCards: [],
      taskReports: entry.taskReports,
    }),
  ).filter((task) =>
    entry.taskReports.some((report) => report.taskId === task.taskId),
  );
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
    </>
  );

  // Verbose keeps the process open. Completion folds as soon as the answer
  // settles; next-input keeps the latest completed turn open until the next
  // message arrives. Historical turns fold under both timings. Live turns
  // keep earlier groups folded so the running row can sit above them.
  useEffect(() => {
    if (!policy.foldCompletedTurns) {
      setProcessOpen(true);
    } else if (live) {
      setProcessOpen(false);
    } else if (wasLive.current) {
      setProcessOpen(false);
    } else if (policy.collapseTiming === "completion") {
      setProcessOpen(false);
    } else {
      setProcessOpen(Boolean(latest));
    }
    wasLive.current = live;
  }, [latest, live, policy.foldCompletedTurns, policy.collapseTiming]);

  const processSeqKey = (entry.processSeqs ?? []).join(",");
  useEffect(() => {
    if (!processOpen || !onRevealProcess || !entry.processPending) {
      setProcessLoading(false);
      return;
    }
    let cancelled = false;
    setProcessLoading(true);
    void onRevealProcess(entry).finally(() => {
      if (!cancelled) setProcessLoading(false);
    });
    return () => {
      cancelled = true;
    };
  }, [processOpen, entry, entry.processPending, processSeqKey, onRevealProcess]);

  const renderProcess = (block: ProcessBlock, index: number) => {
    const current = live && index === lastProcessIndex;
    // Live current group keeps the running head ("正在思考"). Earlier groups
    // fold under "已完成" with no extra title, matching the lead transcript.
    // After settle, only groups behind a reply keep their own head.
    const showHeader = grouped && (current || (!live && index > 0));
    // Settled answers live inside the `ask_user_question` row, so a group
    // that holds one opens by default instead of hiding them behind a
    // collapsed header. The live card is the composer overlay.
    const hasQuestion = block.steps.some(
      (step) =>
        step.kind === "tool" &&
        step.name === "ask_user_question" &&
        !step.running,
    );
    // Headless groups fold with the "已完成" bar. The live current group
    // starts open so thinking can stream; the user can still fold it.
    const open = showHeader
      ? (groupOpen[block.id] ?? (hasQuestion || current || defaultGroupOpen))
      : processOpen || !policy.foldCompletedTurns;
    const toggle = () =>
      setGroupOpen((currentOpen) => ({ ...currentOpen, [block.id]: !open }));
    // Keep every settled process section mounted and fold it with `hidden`, so
    // expanding a finished turn cannot remount rows and replay `row-in`.
    // During a live turn, earlier groups stay folded behind the top bar.
    const visible = current || processOpen || !policy.foldCompletedTurns;
    return (
      <Fragment key={block.id}>
        <div className="process-section" hidden={!visible}>
          {showHeader ? (
            <ProcessGroupHeader
              steps={block.steps}
              live={current}
              open={open}
              onToggle={toggle}
            />
          ) : null}
          <ProcessBody open={open} follow={live && open}>
            <StepRows steps={block.steps} />
            {textsOwnedByProcess(blocks, index, lastTextIndex, foldNonFinal).map(
              (textIndex) => {
                const text = blocks[textIndex];
                if (text.kind !== "text") return null;
                return (
                  <div key={text.id} className="assistant-content process-reply">
                    <ReplyMarkdown
                      text={text.text}
                      streaming={false}
                      citations={citations}
                      tasks={taskMentions}
                    />
                  </div>
                );
              },
            )}
          </ProcessBody>
        </div>
        {index === lastProcessIndex ? cards : null}
      </Fragment>
    );
  };

  const settledBar = (
    <>
      <span className="turn-process-label">
        {summary.prefix}
        {live ? null : summary.duration ? (
          <span className="duration-number">{summary.duration}</span>
        ) : null}
      </span>
      {(live ? earlierCounts : counts) ? (
        <span className="process-counts">{live ? earlierCounts : counts}</span>
      ) : null}
    </>
  );

  const processBar = showProcessBar ? (
    policy.foldCompletedTurns ? (
      <button
        type="button"
        className="turn-process"
        data-state={aborted ? "aborted" : interrupted ? "paused" : failed ? "error" : "done"}
        data-open={processOpen || undefined}
        aria-expanded={processOpen}
        onClick={() => setProcessOpen((value) => !value)}
      >
        {settledBar}
        <Chevron className="turn-process-chevron" />
      </button>
    ) : (
      // Verbose keeps the completed bar expanded and non-collapsible.
      <div
        className="turn-process is-static"
        data-state={aborted ? "aborted" : interrupted ? "paused" : failed ? "error" : "done"}
        data-open
      >
        {settledBar}
      </div>
    )
  ) : null;

  // When a live turn has earlier process groups and no reply between them,
  // keep "正在思考" above the "已完成" fold.
  const liveHeadFirst =
    live &&
    lastProcessIndex >= 0 &&
    !blocks
      .slice(0, lastProcessIndex)
      .some((block) => block.kind === "text");
  const currentProcess =
    liveHeadFirst && blocks[lastProcessIndex]?.kind === "process"
      ? renderProcess(blocks[lastProcessIndex] as ProcessBlock, lastProcessIndex)
      : null;

  return (
    <TaskMentionHost>
    <section
      className={`turn ${live ? "live" : "settled"}`}
      data-entry-id={entry.id}
      data-history={history || undefined}
    >
      {currentProcess}
      {processBar}
      <TurnTaskHeaders tasks={headerTasks} />

      {processOpen &&
      (processLoading || entry.processPending) &&
      lastProcessIndex === -1 ? (
        <div className="attachment-preview-note">{t("task.loadingProcess")}</div>
      ) : null}

      {blocks.map((block, index) => {
        if (liveHeadFirst && index === lastProcessIndex && block.kind === "process") {
          return null;
        }
        return block.kind === "process" ? (
          renderProcess(block, index)
        ) : processOwnedText.has(index) ||
          (finalReplyOnly && index !== lastTextIndex) ? null : (
          <div key={block.id} className="assistant-content">
            <ReplyMarkdown
              text={block.text}
              streaming={live && index === blocks.length - 1}
              citations={citations}
              tasks={taskMentions}
            />
          </div>
        );
      })}

      {lastProcessIndex === -1 ? cards : null}

      {entry.workerSummary ? (
        <div className="assistant-content">
          {entry.workerSummary.title ? <h5>{entry.workerSummary.title}</h5> : null}
          <Markdown
            text={entry.workerSummary.summary}
            citations={citations}
            tasks={taskMentions}
            textInteractionSource
          />
        </div>
      ) : null}

      {entry.presented.length > 0 || workerSummaryFiles.length > 0 ? (
        <div className="card-row card-row-stretch">
          <PresentedFiles
            files={[...entry.presented, ...workerSummaryFiles]}
            tasks={taskMentions}
          />
        </div>
      ) : null}

      {(entry.workspaceChanges ?? []).map((changes, index) => (
        <div
          className="card-row card-row-stretch"
          key={`workspace-changes-${changes.turn}-${index}`}
        >
          <ChangedFiles changes={changes} />
        </div>
      ))}

      {(entry.appMessages?.length ?? 0) > 0 ? (
        <div className="app-message-cards">
          {(entry.appMessages ?? []).map((message) => (
            <AppMessageCard
              key={message.id}
              message={message}
              onOpenApp={onOpenApp}
              apps={apps}
            />
          ))}
        </div>
      ) : null}

      {!live && (aborted || interrupted) ? (
        <div className="stopped-note">
          <span className="stopped-pill">
            {aborted ? t("run.aborted") : t("run.paused")}
          </span>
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

      {!live &&
      !text.trim() &&
      stepCount === 0 &&
      entry.taskReports.length === 0 &&
      (entry.workspaceChanges?.length ?? 0) === 0 &&
      (entry.appMessages?.length ?? 0) === 0 &&
      !entry.workerSummary &&
      !entry.error &&
      !aborted ? (
        <div className="turn-error">{t("turn.empty")}</div>
      ) : null}

      {!live ? (
        <MessageActions
          text={stripCitationLinks(copyText)}
          timestamp={entry.startedAt}
          metrics={entry.metrics}
          durationMs={entry.durationMs}
          latest={latest}
          now={now}
        />
      ) : null}
    </section>
    </TaskMentionHost>
  );
});
