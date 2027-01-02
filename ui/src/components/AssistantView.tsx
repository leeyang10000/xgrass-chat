import {
  Fragment,
  memo,
  useEffect,
  useMemo,
  useRef,
  useState,
  type ReactNode,
} from "react";
import type {
  AssistantEntry,
  Citation,
  ProcessBlock,
  TaskCard,
} from "../types";
import { Chevron } from "../icons";
import { useLocale } from "../lib/locale";
import { ProcessSkeleton } from "../lib/skeleton";
import { usePresentationPolicy } from "../lib/presentation-context";
import { lastTextBlockIndex, textsOwnedByProcess } from "../lib/processOwnedText";
import { formatCountBuckets, processCounts } from "../process-titles";
import { useDrainedText } from "../stream-drain";
import { assistantSteps, assistantText } from "../turns";
import {
  buildAnswerCitations,
  mergeCitations,
  stripCitationLinks,
  type CitationAnswerScope,
} from "../citations";
import { visibleCitationNumbersInRoot } from "../markdown/list-citations";
import { parseGfmWithMath } from "../markdown/parse";
import {
  mergeTaskMentionRefs,
  taskMentionsFromEntry,
  type TaskMentionRef,
} from "../lib/taskMentions";
import { Markdown } from "./Markdown";
import { ScheduleCard } from "./ScheduleCard";
import { PlanFileCard } from "./PlanFileCard";
import { mergePresentedFiles } from "../present";
import { PresentedFiles } from "./PresentedFiles";
import { ChangedFiles } from "./ChangedFiles";
import { TaskMentionHost } from "./TaskMentionHost";
import { TurnTaskHeaders } from "./TurnTaskHeader";
import { AppMessageCard } from "./AppMessageCard";
import { CitationSources } from "./CitationSources";
import { speakText } from "../lib/ttsPlayer";
import {
  MessageActions,
  ProcessPreviewProvider,
  ProcessGroupHeader,
  RunningStatus,
  StepRows,
  formatRunSummary,
} from "./ProcessParts";

/**
 * One reply block. While it is the live tail, only the drained prefix reaches
 * Markdown so a burst of deltas grows a few characters per frame instead of
 * landing whole. The ledger still holds the full `text` for copy and usage.
 */
function ReplyMarkdown({
  text,
  streaming,
  citations,
  citationResolver,
  tasks,
}: {
  text: string;
  streaming: boolean;
  citations: readonly Citation[];
  citationResolver: CitationAnswerScope;
  tasks: readonly TaskMentionRef[];
}) {
  const shown = useDrainedText(text, streaming, { mode: "pace" });
  return (
    <Markdown
      text={shown}
      streaming={streaming}
      citations={citations}
      citationResolver={citationResolver}
      tasks={tasks}
      textInteractionSource={!streaming}
    />
  );
}

/** Process rows stay in the transcript flow; fold with `hidden` so reopen does not remount. */
function ProcessBody({
  children,
  open,
}: {
  children: ReactNode;
  open: boolean;
}) {
  return (
    <div className="process process-group-body" hidden={!open}>
      <div className="process-group-body-inner">{children}</div>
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
  autoSpeak,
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
  /** Speak the settled reply with on-device TTS. */
  autoSpeak?: boolean;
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
  const reportScopes = useMemo(
    () =>
      entry.taskReports
        .filter((report) => (report.citations?.length ?? 0) > 0)
        .map((report) => ({
          taskId: report.taskId,
          citations: report.citations ?? [],
        })),
    [entry.taskReports],
  );
  const summarySnapshot = entry.workerSummary?.citations;
  const directCitations = useMemo(() => {
    if (reportScopes.length > 0) return [];
    if (summarySnapshot && summarySnapshot.length > 0) return summarySnapshot;
    return sessionCitations && sessionCitations.length > 0
      ? mergeCitations([...sessionCitations], entry.citations)
      : entry.citations;
  }, [entry.citations, reportScopes, sessionCitations, summarySnapshot]);
  const replyScope = useMemo(
    () =>
      buildAnswerCitations(
        reportScopes.length > 0
          ? { taskReports: reportScopes }
          : { citations: directCitations },
      ),
    [directCitations, reportScopes],
  );
  const summaryScope = useMemo(
    () =>
      summarySnapshot && summarySnapshot.length > 0
        ? buildAnswerCitations({ citations: summarySnapshot })
        : replyScope,
    [replyScope, summarySnapshot],
  );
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
  const presentedFiles = mergePresentedFiles(
    entry.presented,
    entry.workerSummary?.files ?? [],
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
  const lastTextIndex = lastTextBlockIndex(blocks);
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
      for (const owned of textsOwnedByProcess(blocks, index, true)) {
        processOwnedText.add(owned);
      }
    }
  }
  const visibleCitationNumbers = useMemo(() => {
    if (live) return [];
    const numbers = new Set<number>();
    blocks.forEach((block, index) => {
      if (block.kind !== "text") return;
      if (processOwnedText.has(index)) return;
      if (finalReplyOnly && index !== lastTextIndex) return;
      if (!block.text.trim()) return;
      for (const number of visibleCitationNumbersInRoot(
        parseGfmWithMath(block.text),
        replyScope,
      )) {
        numbers.add(number);
      }
    });
    if (entry.workerSummary?.summary) {
      for (const number of visibleCitationNumbersInRoot(
        parseGfmWithMath(entry.workerSummary.summary),
        summaryScope,
      )) {
        numbers.add(number);
      }
    }
    return [...numbers].sort((left, right) => left - right);
    // `blocks` and `processOwnedText` are derived from the entry/policy each render.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [live, entry, policy, replyScope, summaryScope, processOpen]);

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
      if (
        autoSpeak &&
        !aborted &&
        !interrupted &&
        !failed &&
        copyText.trim()
      ) {
        void speakText(stripCitationLinks(copyText), entry.id);
      }
    } else if (policy.collapseTiming === "completion") {
      setProcessOpen(false);
    } else {
      setProcessOpen(Boolean(latest));
    }
    wasLive.current = live;
  }, [
    latest,
    live,
    policy.foldCompletedTurns,
    policy.collapseTiming,
    autoSpeak,
    aborted,
    interrupted,
    failed,
    copyText,
    entry.id,
  ]);

  const processSeqKey = (entry.processSeqs ?? []).join(",");
  const entryRef = useRef(entry);
  entryRef.current = entry;
  useEffect(() => {
    // Live overlays keep the fold closed so 正在思考 stays the head, but
    // historical process rows still have to load or a reopen wipes them.
    if (!onRevealProcess || !entry.processPending || (!processOpen && !live)) {
      setProcessLoading(false);
      return;
    }
    let cancelled = false;
    setProcessLoading(true);
    void onRevealProcess(entryRef.current).finally(() => {
      if (!cancelled) setProcessLoading(false);
    });
    return () => {
      cancelled = true;
    };
  }, [processOpen, live, entry.processPending, processSeqKey, onRevealProcess]);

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
          <ProcessPreviewProvider steps={block.steps} live={current}>
            {showHeader ? (
              <ProcessGroupHeader
                steps={block.steps}
                live={current}
                open={open}
                onToggle={toggle}
              />
            ) : null}
            <ProcessBody open={open}>
              <StepRows steps={block.steps} />
            </ProcessBody>
          </ProcessPreviewProvider>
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
    <div
      className="turn-process-sticky"
      data-text-interaction-exclude=""
      data-open={
        policy.foldCompletedTurns ? processOpen || undefined : true
      }
    >
      {policy.foldCompletedTurns ? (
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
      )}
    </div>
  ) : null;

  // When a live turn has earlier process groups and no reply between them,
  // keep "正在思考" above the "已完成" fold.
  const liveHeadFirst =
    live &&
    lastProcessIndex >= 0 &&
    !blocks
      .slice(0, lastProcessIndex)
      .some((block, index) => block.kind === "text" && !processOwnedText.has(index));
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
      <TurnTaskHeaders tasks={headerTasks} />
      <div className="turn-process-region">
        {currentProcess}
        {processBar}

        {processOpen &&
        (processLoading || entry.processPending) &&
        lastProcessIndex === -1 ? (
          <ProcessSkeleton label={t("task.loadingProcess")} />
        ) : null}

        {blocks.map((block, index) => {
          if (block.kind !== "process") return null;
          if (liveHeadFirst && index === lastProcessIndex) return null;
          return renderProcess(block, index);
        })}
      </div>

      {blocks.map((block, index) => {
        if (block.kind === "process") return null;
        return processOwnedText.has(index) ||
          (finalReplyOnly && index !== lastTextIndex) ? null : (
          <div key={block.id} className="assistant-content">
            <ReplyMarkdown
              text={block.text}
              streaming={live && index === blocks.length - 1}
              citations={replyScope.citations}
              citationResolver={replyScope}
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
            citations={summaryScope.citations}
            citationResolver={summaryScope}
            tasks={taskMentions}
            textInteractionSource
          />
        </div>
      ) : null}

      {presentedFiles.length > 0 ? (
        <div className="card-row card-row-stretch">
          <PresentedFiles files={presentedFiles} tasks={taskMentions} />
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

      {!live && visibleCitationNumbers.length > 0 ? (
        <CitationSources
          answerId={entry.id}
          scope={replyScope}
          visibleNumbers={visibleCitationNumbers}
        />
      ) : null}

      {!live ? (
        <MessageActions
          entryId={entry.id}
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
