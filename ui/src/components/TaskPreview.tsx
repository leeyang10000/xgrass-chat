import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { ArrowDown, MessageSquarePlus, PanelLeft, PanelLeftClose, X } from "lucide-react";
import type {
  ApprovalAsk,
  AssistantEntry,
  AttachmentRef,
  ChatEvent,
  Citation,
  CompactionJobView,
  Entry,
  PlanModeState,
  PlanReviewAsk,
  PresentedFile,
  QuestionAnswer,
  QuestionAsk,
  QuestionSpec,
  SkillInfo,
  TaskCard,
  TaskPreviewPayload,
  TodoItem,
  UserEntry,
  WorkerSummary,
  WorkspaceMention,
} from "../types";
import {
  applyProcessTurns,
  historyToEntries,
  normalizePreviewTurn,
  workspaceChangesFromRecord,
} from "../history";
import { citationsFromDetails, mergeCitations } from "../citations";
import { presentedFilesFrom, presentedFromDetails, stampPresentedTaskId } from "../present";
import { useFollowScroll } from "../lib/useFollowScroll";
import { useLocale } from "../lib/locale";
import { TranscriptSkeleton } from "../lib/skeleton";
import {
  dialogPortalTarget,
  useDialogChrome,
  useDialogFocus,
  useEscapeLayer,
} from "../lib/useDialogChrome";
import {
  TranscriptPreferencesProvider,
  useCodeBlockCollapsedDefault,
  usePresentationPolicy,
} from "../lib/presentation-context";
import { isDraftTaskStatus, isTerminalTaskStatus, taskStatusKey } from "../lib/taskStatus";
import {
  applyCompactJob,
  compactCommandError,
  compactJobErrorMessage,
  normalizeCompactRows,
} from "../lib/compactJob";
import {
  catalogDeliveryCount,
  createPreviewLoader,
  draftPaneStatusAfterEvent,
  draftPaneTitle,
  hintToPayload,
  mergeStartedDraftPreview,
  normalizeTaskPreview,
  shouldDropWorkerLiveEvent,
  taskDeliveryCount,
  type TaskPreviewHint,
} from "../lib/taskPreview";
import { taskComposerDraftKey } from "../lib/composerDraft";
import { taskRowTitle } from "../lib/taskTitle";
import {
  appendUniqueAttachment,
  registerTaskAttachmentSink,
} from "../lib/taskAttachmentSink";
import { registerTaskQuoteSink } from "../lib/taskQuoteSink";
import { useComposerDraft } from "../lib/useComposerDraft";
import { attachmentRefsFromFiles } from "../lib/localAttachment";
import { extractDraft } from "../mentions";
import { formatBodyWithQuotes } from "../quotes";
import { parseCompactCommand, parseModeCommand } from "../skills";
import {
  EMPTY_LIVE_STREAM,
  EMPTY_SESSION_STATS,
  clearLiveMeter,
  foldSessionStats,
  hasTokenUsage,
  normalizeSessionStats,
  pushLiveDelta,
  settleLiveMeter,
  type LiveStreamState,
} from "../session-stats";
import { transport } from "../transport";
import {
  addPresentedFiles,
  addWorkspaceChanges,
  appendText,
  appendThinking,
  applyContextUsage,
  applyTaskPreviewMessage,
  bindQuestionAsk,
  continueLatestAssistant,
  finishThinking,
  latestAssistantIndex,
  newAssistant,
  reopenLiveAssistant,
  settleAssistant,
  settleLiveAssistants,
  settleQuestionAsk,
  startTurn,
  startTool,
  uid,
  updateTool,
  withLatestAssistant,
} from "../turns";
import { AssistantView } from "./AssistantView";
import {
  CitationPanelHost,
  CitationSourcesProvider,
} from "./CitationSources";
import { Composer } from "./Composer";
import type { ApprovalPending } from "./ApprovalCard";
import type { QueuedMessage } from "./QueuePanel";
import {
  detectTodoSidebarOpen,
  saveTodoSidebarOpen,
  TodoSidebar,
} from "./TodoSidebar";
import { TurnRail } from "./TurnRail";
import { CompactRow, UserRow } from "./UserRow";

const loadTaskPreview = createPreviewLoader(async (taskId, view) =>
  normalizeTaskPreview(await transport.taskPreview(taskId, { view })),
);

function summaryFiles(value: unknown, taskId?: number): PresentedFile[] {
  const files = presentedFilesFrom(value);
  return taskId != null ? stampPresentedTaskId(files, taskId) : files;
}

function summaryCitations(value: unknown): Citation[] {
  if (!value || typeof value !== "object") return [];
  return citationsFromDetails(value as Record<string, unknown>);
}

/** The newest `todo_write` checklist in the child transcript, if any. */
function latestTodos(entries: Entry[]): TodoItem[] {
  for (let i = entries.length - 1; i >= 0; i--) {
    const entry = entries[i];
    if (entry.kind !== "assistant") continue;
    for (let b = entry.blocks.length - 1; b >= 0; b--) {
      const block = entry.blocks[b];
      if (block.kind !== "process") continue;
      for (let k = block.steps.length - 1; k >= 0; k--) {
        const step = block.steps[k];
        if (step.kind !== "tool" || step.name !== "todo_write") continue;
        const raw = step.todos ?? step.details?.todos ?? step.args?.todos;
        if (!Array.isArray(raw)) continue;
        const items = (raw as TodoItem[]).filter(
          (item) => item && typeof item.content === "string",
        );
        if (items.length > 0) return items;
      }
    }
  }
  return [];
}

/** A still-running task's last reply is live; history replay marks every row settled. */
function resumeIfRunning(entries: Entry[], status: string): Entry[] {
  if (status !== "running" && status !== "waiting_user") {
    return normalizeCompactRows(entries);
  }
  return normalizeCompactRows(withLatestAssistant(entries, reopenLiveAssistant));
}

function userEntry(
  text: string,
  picked: File[],
  options: { id?: string; timestamp?: number; queued?: boolean; plan?: boolean } = {},
): UserEntry {
  return {
    kind: "user",
    id: options.id ?? uid("user"),
    text,
    timestamp: options.timestamp ?? Date.now(),
    attachments: attachmentRefsFromFiles(picked),
    queued: options.queued,
    plan: options.plan,
  };
}

function compactErrorEntry(message: string): Entry {
  return {
    kind: "compact",
    id: uid("compact"),
    timestamp: Date.now(),
    count: 0,
    summary: "",
    error: message,
  };
}

function normalizeQuestionAsk(requestId: string, questions: QuestionSpec[]): QuestionAsk {
  return {
    requestId,
    questions: questions.map((item, index) => ({
      id: item.id?.trim() || `q${index + 1}`,
      question: item.question,
      header: item.header ?? "",
      options: item.options ?? [],
      multi_select: Boolean(item.multi_select),
    })),
  };
}

function normalizeAttachments(value: unknown): AttachmentRef[] | undefined {
  if (!Array.isArray(value)) return undefined;
  const attachments = value.flatMap((raw) => {
    if (!raw || typeof raw !== "object") return [];
    const entry = raw as Record<string, unknown>;
    if (typeof entry.name !== "string") return [];
    return [
      {
        name: entry.name,
        path: typeof entry.path === "string" ? entry.path : "",
        size: typeof entry.size === "number" ? entry.size : undefined,
      },
    ];
  });
  return attachments.length > 0 ? attachments : undefined;
}

function skillsFromPayload(data: TaskPreviewPayload): SkillInfo[] {
  if (data.skills && data.skills.length > 0) return data.skills;
  return data.class.skills.map((skill) => ({
    name: skill.name,
    description: skill.description,
  }));
}

function reviewBelongsToTask(
  review: { taskId?: number | null; subAgentId?: number | null },
  taskId: number,
  subAgentId: number,
): boolean {
  if (review.taskId != null) return review.taskId === taskId;
  if (review.subAgentId != null) return review.subAgentId === subAgentId;
  return false;
}

function modeLabel(t: ReturnType<typeof useLocale>["t"], status: string): string {
  return status ? t(taskStatusKey(status)) : "";
}

/**
 * Sub-agent conversation: the same transcript + Composer as the main chat
 * pane, bound to one task's child session. `pane` fills the host chat column;
 * `dialog` is the legacy overlay (unused by the host shell).
 */
export function TaskPreview({
  taskId,
  hint,
  card: listCard,
  focusRequest = 0,
  onDraftStarted,
  layout = "dialog",
  onClose,
  onOpenLibrary,
  approval = null,
  pendingApproval = null,
  onAnswerApproval = () => {},
  autoAsrSend = false,
}: {
  taskId: number;
  hint?: TaskPreviewHint;
  /** Live sidebar row; supplies the title a started draft receives. */
  card?: TaskCard;
  /** Bumped to move focus back into an already open composer. */
  focusRequest?: number;
  /** The host accepted a draft's first message. */
  onDraftStarted?: (taskId: number) => void;
  layout?: "dialog" | "pane";
  onClose: () => void;
  /** Offered in the header once the task has delivered files. */
  onOpenLibrary?: (taskId: number) => void;
  approval?: ApprovalAsk | null;
  pendingApproval?: ApprovalPending | null;
  onAnswerApproval?: (allowed: boolean, always?: boolean) => void;
  autoAsrSend?: boolean;
}) {
  const { t } = useLocale();
  const tRef = useRef(t);
  tRef.current = t;
  const pane = layout === "pane";
  useDialogChrome(!pane);
  const presentationPolicy = usePresentationPolicy();
  const codeBlockCollapsed = useCodeBlockCollapsedDefault();
  const hintRef = useRef(hint);
  hintRef.current = hint;
  const [payload, setPayload] = useState<TaskPreviewPayload | null>(() =>
    hintToPayload(taskId, hint),
  );
  const [full, setFull] = useState(false);
  const [settledDeliveries, setSettledDeliveries] = useState(0);
  const [todoSidebarOpen, setTodoSidebarOpen] = useState(detectTodoSidebarOpen);
  const fullRef = useRef(false);
  const [entries, setEntries] = useState<Entry[]>([]);
  const [catalog, setCatalog] = useState<Citation[]>([]);
  const [now, setNow] = useState(() => Date.now());
  const [error, setError] = useState("");
  const [retry, setRetry] = useState<{
    attempt: number;
    maxAttempts: number;
  } | null>(null);
  const [draft, setDraft] = useState("");
  const [files, setFiles] = useState<File[]>([]);
  const [mentions, setMentions] = useState<WorkspaceMention[]>([]);
  const [quotes, setQuotes] = useState<string[]>([]);
  const nodeId = transport.getConnection()?.id ?? null;
  useComposerDraft({
    storageKey: nodeId ? taskComposerDraftKey(nodeId, taskId) : null,
    value: draft,
    files,
    mentions,
    quotes,
    onRestore: (snapshot) => {
      setDraft(snapshot.text);
      setFiles(snapshot.files);
      setMentions(snapshot.mentions);
      setQuotes(snapshot.quotes);
    },
  });
  const [queue, setQueue] = useState<QueuedMessage[]>([]);
  const queueRef = useRef<QueuedMessage[]>([]);
  const commitQueue = useCallback((next: QueuedMessage[]) => {
    queueRef.current = next;
    setQueue(next);
  }, []);
  const [busySend, setBusySend] = useState<"queue" | "now">("queue");
  const [planMode, setPlanMode] = useState<PlanModeState>({ active: false, pending: false });
  const [skills, setSkills] = useState<SkillInfo[]>([]);
  const [stats, setStats] = useState(EMPTY_SESSION_STATS);
  const [liveStream, setLiveStream] = useState<LiveStreamState>(EMPTY_LIVE_STREAM);
  const liveStreamRef = useRef<LiveStreamState>(EMPTY_LIVE_STREAM);
  const commitLiveStream = useCallback((next: LiveStreamState) => {
    liveStreamRef.current = next;
    setLiveStream(next);
  }, []);
  const [question, setQuestion] = useState<QuestionAsk | null>(null);
  const [planReview, setPlanReview] = useState<PlanReviewAsk | null>(null);
  const [focusSignal, setFocusSignal] = useState(1);
  useEffect(() => {
    if (focusRequest > 0) setFocusSignal((value) => value + 1);
  }, [focusRequest]);
  // Tasks opened as drafts swap their placeholder title once started.
  const [fromDraft, setFromDraft] = useState(() => isDraftTaskStatus(hint?.status));
  const [draftMessage, setDraftMessage] = useState("");
  const fromDraftRef = useRef(fromDraft);
  const draftSentRef = useRef(false);
  const draftRefreshRef = useRef<Promise<void> | null>(null);
  const onDraftStartedRef = useRef(onDraftStarted);
  onDraftStartedRef.current = onDraftStarted;
  const mountedRef = useRef(true);
  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
    };
  }, []);
  useEffect(() => {
    return registerTaskQuoteSink((text) => {
      setQuotes((current) => [...current, text]);
      setFocusSignal((value) => value + 1);
    });
  }, []);
  useEffect(() => {
    return registerTaskAttachmentSink((file) => {
      setFiles((current) => appendUniqueAttachment(current, file));
      setFocusSignal((value) => value + 1);
    });
  }, []);
  const modeRequestRef = useRef<Promise<void> | null>(null);
  const answeredQuestionRef = useRef<string | null>(null);
  const sessionIdRef = useRef<string | null>(null);
  const subAgentIdRef = useRef(0);
  const statusRef = useRef("");
  const wasRunningRef = useRef(false);
  const stopRequestedRef = useRef(false);

  // Overlay must inert the host chat so keyboard/input/drop stay in the dialog.
  // The inline pane *is* the chat column, so it must not lock itself out.
  useEffect(() => {
    if (pane) return;
    const host = document.querySelector<HTMLElement>(".chat-pane");
    if (!host) return;
    host.setAttribute("inert", "");
    return () => {
      host.removeAttribute("inert");
    };
  }, [pane]);

  const dialogRef = useDialogFocus(!pane);
  // useDialogFocus lands on the first chrome button; move to the composer.
  useEffect(() => {
    dialogRef.current
      ?.querySelector<HTMLTextAreaElement>(`#task-input-${taskId}`)
      ?.focus({ preventScroll: true });
  }, [taskId]);
  const scrollRef = useRef<HTMLDivElement>(null);
  const messagesRef = useRef<HTMLDivElement>(null);
  const {
    viewportRef,
    headerRef,
    composerRef,
    showBack,
    followRef,
    scrollTo,
    scheduleFollow,
    handleScroll,
    backToBottom,
    pinFollow,
    stickOnOpen,
    releaseFollow,
  } = useFollowScroll(scrollRef, { contentRef: messagesRef });
  const catalogRef = useRef<Citation[]>([]);
  const onCloseRef = useRef(onClose);
  onCloseRef.current = onClose;

  const task = payload?.task;
  const subAgent = payload?.subAgent;
  const status = task?.status ?? "";
  statusRef.current = status;
  subAgentIdRef.current = subAgent?.id ?? task?.subAgentId ?? subAgentIdRef.current;
  if (task && task.sessionId !== undefined) {
    sessionIdRef.current = task.sessionId ?? null;
  }
  const deleted = subAgent?.status === "deleted";
  const isDraft = isDraftTaskStatus(status);

  /** Pull the derived title, worker and session of a started draft. */
  const refreshStartedDraft = useCallback(() => {
    if (draftRefreshRef.current) return draftRefreshRef.current;
    const request = (async () => {
      for (const delay of [0, 600, 2000]) {
        if (delay > 0) await new Promise((resolve) => setTimeout(resolve, delay));
        if (!mountedRef.current) return;
        try {
          const fresh = await loadTaskPreview(taskId, "meta");
          if (!mountedRef.current) return;
          if (isDraftTaskStatus(fresh.task.status)) continue;
          setPayload((current) =>
            current ? mergeStartedDraftPreview(current, fresh) : current,
          );
          setSkills(skillsFromPayload(fresh));
          const title = fresh.task.title?.trim() ?? "";
          const retitled = title !== "" && title !== (hintRef.current?.title ?? "").trim();
          if (fresh.task.task.trim() || retitled) return;
        } catch {
          // The sidebar refresh still supplies the title.
        }
      }
    })().finally(() => {
      draftRefreshRef.current = null;
    });
    draftRefreshRef.current = request;
    return request;
  }, [taskId]);
  const running =
    !deleted &&
    (status === "running" || status === "retrying" || status === "waiting_user");
  const live = entries.some(
    (entry) => entry.kind === "assistant" && entry.live && !entry.finalized,
  );

  useEffect(() => {
    let cancelled = false;
    void transport
      .getSettings()
      .then((settings) => {
        if (!cancelled) {
          setBusySend(settings.busySend === "now" ? "now" : "queue");
        }
      })
      .catch(() => {
        // Keep the default queue preference.
      });
    return () => {
      cancelled = true;
    };
  }, [taskId]);

  useEscapeLayer(true, () => onCloseRef.current());

  useEffect(() => {
    if (pane) return;
    const previous = document.body.style.overflow;
    document.body.style.overflow = "hidden";
    return () => {
      document.body.style.overflow = previous;
    };
  }, [pane]);

  useEffect(() => {
    let cancelled = false;
    let unlisten: (() => void) | null = null;
    let catalogKnown = false;
    fullRef.current = false;
    setFull(false);
    setSettledDeliveries(0);
    setPayload(hintToPayload(taskId, hintRef.current));
    setEntries([]);
    setError("");
    setRetry(null);
    setCatalog([]);
    catalogRef.current = [];
    setStats(EMPTY_SESSION_STATS);
    commitLiveStream(EMPTY_LIVE_STREAM);
    setQuestion(null);
    setPlanReview(null);
    setPlanMode({ active: false, pending: false });
    setSkills([]);
    answeredQuestionRef.current = null;
    sessionIdRef.current = hintRef.current?.sessionId ?? null;
    fromDraftRef.current = isDraftTaskStatus(hintRef.current?.status);
    draftSentRef.current = false;
    setFromDraft(fromDraftRef.current);
    setDraftMessage("");

    const rememberCatalog = (incoming: Citation[]) => {
      if (incoming.length === 0) return;
      const merged = mergeCitations(catalogRef.current, incoming);
      if (merged === catalogRef.current) return;
      catalogRef.current = merged;
      setCatalog(merged);
    };

    const compactionJobError = (job: CompactionJobView): string | undefined =>
      compactJobErrorMessage(tRef.current, job);

    // The host records deliveries before announcing that the run settled.
    const refreshDeliveries = () => {
      if (!catalogKnown) return;
      transport.taskPreview(taskId, { view: "meta" }).then(
        (fresh) => {
          const count = catalogDeliveryCount(fresh);
          if (cancelled || count === undefined) return;
          setSettledDeliveries((current) => Math.max(current, count));
        },
        () => {
          // Keep the last known count.
        },
      );
    };

    const apply = (event: ChatEvent) => {
      if (cancelled) return;
      if (event.type === "plan-review-ask") {
        if (!reviewBelongsToTask(event, taskId, subAgentIdRef.current)) return;
        setPlanReview({
          requestId: event.request_id,
          plan: event.plan,
          title: event.title,
          path: event.path,
        });
        setFocusSignal((value) => value + 1);
        return;
      }
      if (event.type === "live-snapshot") {
        const reviews = (event.plan_reviews ?? []).filter((item) =>
          reviewBelongsToTask(item, taskId, subAgentIdRef.current),
        );
        if (reviews.length > 0) {
          const item = reviews[0];
          setPlanReview((current) =>
            current ?? {
              requestId: item.request_id,
              plan: item.plan,
              title: item.title,
              path: item.path ?? undefined,
            },
          );
          setFocusSignal((value) => value + 1);
        }
        return;
      }
      if (event.type === "compaction-job") {
        if (
          sessionIdRef.current &&
          event.job.sessionId === sessionIdRef.current
        ) {
          setEntries((previous) =>
            applyCompactJob(
              previous,
              event.job,
              compactionJobError(event.job),
              latestAssistantIndex(previous),
            ),
          );
        }
        return;
      }
      if (
        event.type === "subagent" ||
        event.type === "subagent-settled" ||
        event.type === "subagent-summary"
      ) {
        const id = event.agent.taskId;
        if (typeof id !== "number" || id !== taskId) return;
      }
      if (event.type === "subagent-summary") {
        const agent = event.agent;
        const text = typeof agent.summary === "string" ? agent.summary : "";
        if (!text) return;
        const snapshot =
          agent.citations &&
          typeof agent.citations === "object" &&
          Array.isArray(agent.citations)
            ? citationsFromDetails(agent as Record<string, unknown>)
            : [];
        const citations =
          snapshot.length > 0 ? snapshot : [...catalogRef.current];
        const workerSummary: WorkerSummary = {
          title: typeof agent.title === "string" ? agent.title : undefined,
          summary: text,
          files: summaryFiles(agent.files, taskId),
          ...(citations.length > 0 ? { citations } : {}),
        };
        setEntries((previous) => {
          if (latestAssistantIndex(previous) === -1) {
            return [
              ...previous,
              {
                ...newAssistant(),
                live: false,
                finalized: true,
                stopReason: "stop",
                workerSummary,
              },
            ];
          }
          return withLatestAssistant(previous, (assistant) => ({
            ...assistant,
            workerSummary,
          }));
        });
        return;
      }
      if (event.type === "subagent-settled") {
        catalogRef.current = [];
        setCatalog([]);
        commitLiveStream(settleLiveMeter(liveStreamRef.current));
        setRetry(null);
        setQuestion(null);
        setPlanReview(null);
        const reason =
          typeof event.agent.stopReason === "string" ? event.agent.stopReason : "";
        if (reason === "completed") refreshDeliveries();
        setPayload((current) =>
          current
            ? {
                ...current,
                task: {
                  ...current.task,
                  status:
                    reason === "completed"
                      ? "completed"
                      : reason === "interrupted"
                        ? "interrupted"
                        : reason
                          ? "failed"
                          : "sleeping",
                },
              }
            : current,
        );
        setEntries((previous) =>
          withLatestAssistant(previous, (assistant) =>
            settleAssistant(
              assistant,
              typeof event.agent.stopReason === "string"
                ? event.agent.stopReason
                : "stop",
            ),
          ),
        );
        return;
      }
      if (event.type !== "subagent") return;
      const agent = event.agent;
      const kind = typeof agent.event === "string" ? agent.event : "";
      if (fromDraftRef.current) {
        const childId = typeof agent.childId === "string" ? agent.childId : "";
        if (childId && !sessionIdRef.current && kind !== "mode") {
          // Starting may hand the draft to a different worker instance.
          const workerId =
            typeof agent.subAgentId === "number" ? agent.subAgentId : subAgentIdRef.current;
          sessionIdRef.current = childId;
          subAgentIdRef.current = workerId;
          setPayload((current) =>
            current && !current.task.sessionId
              ? {
                  ...current,
                  task: { ...current.task, sessionId: childId, subAgentId: workerId },
                  subAgent: { ...current.subAgent, id: workerId },
                }
              : current,
          );
        }
        if (kind === "message" && typeof agent.text === "string" && agent.text) {
          const text = agent.text;
          setDraftMessage((current) => current || text);
        }
        const started = isDraftTaskStatus(statusRef.current)
          ? draftPaneStatusAfterEvent(
              kind,
              typeof agent.status === "string" ? agent.status : undefined,
            )
          : undefined;
        if (started) {
          // Another client started this draft.
          setPayload((current) =>
            current && isDraftTaskStatus(current.task.status)
              ? { ...current, task: { ...current.task, status: started } }
              : current,
          );
          void refreshStartedDraft();
        }
      }
      if (!kind) return;
      if (shouldDropWorkerLiveEvent(stopRequestedRef.current, kind)) return;
      const turn = typeof agent.turn === "number" ? agent.turn : 0;
      if (kind === "retry") {
        setRetry({
          attempt: typeof agent.attempt === "number" ? agent.attempt : 0,
          maxAttempts:
            typeof agent.maxAttempts === "number" ? agent.maxAttempts : 1,
        });
        setPayload((current) =>
          current
            ? { ...current, task: { ...current.task, status: "retrying" } }
            : current,
        );
        return;
      }
      setRetry(null);
      if (kind === "mode") {
        setPlanMode({
          active: agent.active === true,
          pending: agent.pending === true,
        });
        return;
      }
      if (kind === "waiting-user") {
        const questions = Array.isArray(agent.questions)
          ? (agent.questions as QuestionSpec[])
          : [];
        const requestId =
          typeof agent.requestId === "string" && agent.requestId
            ? agent.requestId
            : "live";
        const ask = normalizeQuestionAsk(requestId, questions);
        setPayload((current) =>
          current
            ? {
                ...current,
                task: { ...current.task, status: "waiting_user" },
                pendingQuestion: { requestId, questions },
              }
            : current,
        );
        setQuestion(ask);
        setFocusSignal((value) => value + 1);
        setEntries((previous) =>
          withLatestAssistant(previous, (assistant) => bindQuestionAsk(assistant, ask)),
        );
        return;
      }
      if (kind === "question-answered" || kind === "question-unanswered") {
        setPayload((current) =>
          current
            ? {
                ...current,
                task: { ...current.task, status: "running" },
                pendingQuestion: undefined,
              }
            : current,
        );
        setQuestion(null);
        setFocusSignal((value) => value + 1);
        return;
      }
      if (kind === "interrupted") {
        commitLiveStream(settleLiveMeter(liveStreamRef.current));
        setPayload((current) =>
          current
            ? {
                ...current,
                task: { ...current.task, status: "interrupted" },
                pendingQuestion: undefined,
              }
            : current,
        );
        setQuestion(null);
        setPlanReview(null);
        setEntries((previous) =>
          withLatestAssistant(previous, (assistant) =>
            settleAssistant(assistant, "interrupted"),
          ),
        );
        return;
      }
      if (kind === "turn-start") {
        commitLiveStream(settleLiveMeter(liveStreamRef.current));
        setStats((previous) =>
          foldSessionStats(previous, { type: "turn-start", turn }),
        );
      } else if (kind === "step-start") {
        const step = typeof agent.step === "number" ? agent.step : 0;
        commitLiveStream(settleLiveMeter(liveStreamRef.current));
        setStats((previous) =>
          foldSessionStats(previous, { type: "step-start", turn, step }),
        );
        return;
      } else if (kind === "context") {
        const contextEvent = {
          ...(agent as unknown as Record<string, unknown>),
          type: "context",
        } as Extract<ChatEvent, { type: "context" }>;
        if (hasTokenUsage(contextEvent)) {
          commitLiveStream(clearLiveMeter(liveStreamRef.current));
        }
        setStats((previous) => foldSessionStats(previous, contextEvent));
      }
      if (kind === "text-delta" || kind === "reasoning-delta") {
        const delta = typeof agent.text === "string" ? agent.text : "";
        if (delta) {
          commitLiveStream({
            ...liveStreamRef.current,
            meter: pushLiveDelta(liveStreamRef.current.meter, delta, Date.now()),
          });
        }
      }
      if (kind === "message") {
        setPayload((current) =>
          current &&
          !isTerminalTaskStatus(current.task.status) &&
          (current.task.status === "pending" || current.task.status === "sleeping")
            ? { ...current, task: { ...current.task, status: "running" } }
            : current,
        );
      }
      if (
        kind === "turn-start" ||
        kind === "text-delta" ||
        kind === "tool-start" ||
        kind === "tool-end" ||
        kind === "context"
      ) {
        setPayload((current) =>
          current && current.task.status === "retrying"
            ? { ...current, task: { ...current.task, status: "running" } }
            : current,
        );
      }
      setEntries((previous) => {
        switch (kind) {
          case "message": {
            const text = typeof agent.text === "string" ? agent.text : "";
            const attachments = normalizeAttachments(agent.attachments);
            return applyTaskPreviewMessage(previous, {
              text,
              attachments,
            });
          }
          case "turn-start":
            // Match the lead transcript: only split after a text reply.
            // Worker rounds without a reply stay in the current process group
            // so "正在思考" stays the live head and finished work folds inside.
            return continueLatestAssistant(previous, (assistant) =>
              startTurn(assistant),
            );
          case "text-delta": {
            const delta = typeof agent.text === "string" ? agent.text : "";
            if (!delta) return previous;
            return continueLatestAssistant(previous, (assistant) =>
              appendText(finishThinking(assistant), delta),
            );
          }
          case "reasoning-delta": {
            const delta = typeof agent.text === "string" ? agent.text : "";
            if (!delta) return previous;
            return continueLatestAssistant(previous, (assistant) =>
              appendThinking(assistant, delta),
            );
          }
          case "tool-start": {
            const name = typeof agent.tool === "string" ? agent.tool : "tool";
            const id =
              typeof agent.toolCallId === "string" ? agent.toolCallId : uid("child-tool");
            const args =
              agent.args && typeof agent.args === "object"
                ? (agent.args as Record<string, unknown>)
                : {};
            return continueLatestAssistant(previous, (assistant) =>
              startTool(finishThinking(assistant), {
                kind: "tool",
                id,
                name,
                args,
                content: "",
                isError: false,
                running: true,
                details: null,
              }),
            );
          }
          case "tool-end": {
            const id = typeof agent.toolCallId === "string" ? agent.toolCallId : "";
            if (!id) return previous;
            const content = typeof agent.content === "string" ? agent.content : "";
            const details =
              agent.details && typeof agent.details === "object"
                ? (agent.details as Record<string, unknown>)
                : null;
            const citations = citationsFromDetails(details);
            if (citations.length > 0) rememberCatalog(citations);
            const presented =
              typeof agent.tool === "string" && agent.tool === "present"
                ? presentedFromDetails(details)
                : [];
            return continueLatestAssistant(previous, (assistant) => {
              const updated = updateTool(assistant, id, (step) => ({
                ...step,
                content: content || step.content,
                isError: Boolean(agent.isError),
                running: false,
                details: details || step.details,
                ask: undefined,
              }));
              const withFiles =
                presented.length > 0
                  ? addPresentedFiles(updated, presented)
                  : updated;
              if (citations.length === 0) return withFiles;
              const merged = mergeCitations(withFiles.citations, citations);
              return merged === withFiles.citations
                ? withFiles
                : { ...withFiles, citations: merged };
            });
          }
          case "context":
            return withLatestAssistant(previous, (assistant) =>
              applyContextUsage(assistant, agent as unknown as Parameters<typeof applyContextUsage>[1]),
            );
          case "error": {
            const message = typeof agent.message === "string" ? agent.message : "";
            return continueLatestAssistant(previous, (assistant) => ({
              ...assistant,
              error: message,
            }));
          }
          case "workspace-changes": {
            const changes = workspaceChangesFromRecord(agent.workspaceChanges);
            if (!changes) return previous;
            return withLatestAssistant(previous, (assistant) =>
              addWorkspaceChanges(assistant, changes),
            );
          }
          case "turn-end": {
            return withLatestAssistant(previous, (assistant) => ({
              ...settleAssistant(
                assistant,
                typeof agent.reason === "string" ? agent.reason : "stop",
              ),
              turnCount: Math.max(1, turn),
            }));
          }
          default:
            return previous;
        }
      });
    };

    const accept = (data: TaskPreviewPayload, incomingFull: boolean) => {
      if (cancelled) return false;
      if (!incomingFull && fullRef.current) return false;
      catalogKnown = catalogDeliveryCount(data) !== undefined;
      if (incomingFull) {
        fullRef.current = true;
        setFull(true);
      }
      if (isDraftTaskStatus(data.task.status) && !fromDraftRef.current) {
        fromDraftRef.current = true;
        setFromDraft(true);
      }
      const incoming = stopRequestedRef.current
        ? { ...data, task: { ...data.task, status: "interrupted" } }
        : data;
      if (draftSentRef.current) {
        // The first message went out before this response arrived.
        setPayload((current) =>
          current
            ? {
                ...incoming,
                task: {
                  ...incoming.task,
                  status: current.task.status,
                  sessionId: incoming.task.sessionId ?? current.task.sessionId ?? null,
                },
              }
            : incoming,
        );
        setSkills(skillsFromPayload(data));
        sessionIdRef.current = data.task.sessionId ?? sessionIdRef.current;
        return incomingFull;
      }
      setPayload(incoming);
      setSkills(skillsFromPayload(data));
      if (data.mode) setPlanMode(data.mode);
      sessionIdRef.current = data.task.sessionId ?? null;
      if (incomingFull && data.stats) {
        setStats(normalizeSessionStats(data.stats));
        commitLiveStream(EMPTY_LIVE_STREAM);
      }
      return incomingFull;
    };

    void (async () => {
      try {
        const wantsMeta = hintRef.current == null;
        const fullPromise = loadTaskPreview(taskId, "outline");
        if (wantsMeta) {
          void loadTaskPreview(taskId, "meta").then(
            (data) => {
              accept(data, false);
            },
            () => {
              // Full fetch reports the failure; a missing meta view must not
              // blank the overlay while the transcript is still loading.
            },
          );
        }
        const data = await fullPromise;
        if (!accept(data, true)) return;
        const entries = [
          ...resumeIfRunning(
            historyToEntries({ messages: data.messages, schedules: [] }).entries,
            stopRequestedRef.current ? "interrupted" : data.task.status,
          ),
        ];
        if (data.pendingQuestion) {
          setQuestion(
            normalizeQuestionAsk(
              data.pendingQuestion.requestId,
              data.pendingQuestion.questions,
            ),
          );
        }
        const hasAttachedSummary = entries.some(
          (entry) => entry.kind === "assistant" && entry.workerSummary,
        );
        if (
          !hasAttachedSummary &&
          data.summary &&
          typeof data.summary.summary === "string"
        ) {
          // Older logs may lack the per-round summary event; keep the trailing
          // payload fallback visible as one summary-only assistant row.
          entries.push({
            ...newAssistant(Date.now()),
            live: false,
            finalized: true,
            stopReason: "stop",
            workerSummary: {
              title:
                typeof data.summary.title === "string"
                  ? data.summary.title
                  : undefined,
              summary: data.summary.summary,
              files: summaryFiles(data.summary.files, taskId),
              ...(summaryCitations(data.summary).length > 0
                ? { citations: summaryCitations(data.summary) }
                : {}),
            },
          });
        }
        setEntries((previous) =>
          draftSentRef.current && previous.length > 0 ? previous : entries,
        );
        unlisten = await transport.subscribe(apply);
        if (cancelled) {
          unlisten();
          unlisten = null;
        }
      } catch (reason) {
        if (!cancelled) {
          setError((reason as Error)?.message || String(reason));
        }
      }
    })();

    return () => {
      cancelled = true;
      unlisten?.();
    };
  }, [taskId, commitQueue, commitLiveStream, refreshStartedDraft]);

  // The sidebar row can learn about a start this pane missed.
  const listStatus = listCard?.status;
  const listFilled = Boolean(listCard?.task.trim());
  const paneFilled = Boolean(task?.task.trim());
  useEffect(() => {
    if (!fromDraft || !full || !listStatus || isDraftTaskStatus(listStatus)) return;
    if (isDraft || (listFilled && !paneFilled)) void refreshStartedDraft();
  }, [fromDraft, full, listStatus, listFilled, paneFilled, isDraft, refreshStartedDraft]);

  const deliveryCount = useMemo(
    () => Math.max(settledDeliveries, taskDeliveryCount(payload, entries)),
    [settledDeliveries, payload, entries],
  );
  const todos = useMemo(() => latestTodos(entries), [entries]);
  const hasTodos = todos.length > 0;
  const showTodoSidebar = hasTodos && todoSidebarOpen;
  const turnLoads = useRef(new Map<string, Promise<void>>());
  const revealProcess = useCallback(
    async (entry: AssistantEntry) => {
      const seqs = entry.processSeqs ?? [];
      const applyTurns = (turns: Parameters<typeof applyProcessTurns>[1]) => {
        setEntries((previous) =>
          previous.map((item) =>
            item.kind === "assistant" && item.id === entry.id
              ? applyProcessTurns(item, turns)
              : item,
          ),
        );
      };
      if (seqs.length === 0) {
        applyTurns([]);
        return;
      }
      const key = `${entry.id}:${seqs.join(",")}`;
      const existing = turnLoads.current.get(key);
      if (existing) return existing;
      const promise = (async () => {
        try {
          const turns = await Promise.all(
            seqs.map(async (seq) =>
              normalizePreviewTurn(await transport.taskPreviewTurn(taskId, seq), seq),
            ),
          );
          applyTurns(turns);
        } catch {
          // Keep the pending process row retryable instead of clearing it.
        }
      })().finally(() => {
        if (turnLoads.current.get(key) === promise) {
          turnLoads.current.delete(key);
        }
      });
      turnLoads.current.set(key, promise);
      return promise;
    },
    [taskId],
  );

  useEffect(() => {
    for (const entry of entries) {
      if (entry.kind === "assistant" && entry.live && entry.processPending) {
        void revealProcess(entry);
      }
    }
  }, [entries, revealProcess]);

  useEffect(() => {
    if (!live && !running) return;
    setNow(Date.now());
    const timer = window.setInterval(() => setNow(Date.now()), 1000);
    return () => window.clearInterval(timer);
  }, [live, running]);

  const transcript = useMemo(() => {
    if (entries.length === 0) return null;
    return entries.map((entry) => {
      if (entry.kind === "user") {
        return <UserRow key={entry.id} entry={entry} history />;
      }
      if (entry.kind === "compact") {
        return <CompactRow key={entry.id} entry={entry} />;
      }
      if (entry.kind === "assistant") {
        return (
          <AssistantView
            key={entry.id}
            entry={entry}
            now={now}
            history
            latest={entry === entries[entries.length - 1]}
            sessionCitations={catalog}
            onRevealProcess={
              entry.processPending ? revealProcess : undefined
            }
          />
        );
      }
      return null;
    });
  }, [entries, catalog, now, revealProcess]);

  useLayoutEffect(() => {
    if (followRef.current) scrollTo();
  }, [entries, question?.requestId, planReview?.requestId, retry, followRef, scrollTo]);

  const openStickRef = useRef(false);
  useLayoutEffect(() => {
    if (!full) {
      openStickRef.current = false;
      return;
    }
    if (openStickRef.current) return;
    openStickRef.current = true;
    return stickOnOpen();
  }, [full, stickOnOpen]);

  const changeTaskMode = useCallback(
    (active: boolean) => {
      const request = transport
        .setTaskMode(taskId, active)
        .then((next) => {
          setPlanMode(next);
        })
        .catch(() => {
          // Keep the previous chip when the worker rejects the switch.
        });
      modeRequestRef.current = request;
      void request.finally(() => {
        if (modeRequestRef.current === request) modeRequestRef.current = null;
      });
      return request;
    },
    [taskId],
  );

  const enqueue = (
    text: string,
    picked: File[],
    refs: WorkspaceMention[],
    plan = false,
  ) => {
    commitQueue([
      ...queueRef.current,
      {
        id: uid("queued"),
        text,
        files: picked,
        mentions: refs,
        plan,
        createdAt: Date.now(),
      },
    ]);
    setDraft("");
    setFiles([]);
    setMentions([]);
    setQuotes([]);
    setFocusSignal((value) => value + 1);
  };

  const sendMessage = (
    text: string,
    picked: File[],
    refs: WorkspaceMention[],
    plan: boolean,
    options: {
      entry?: UserEntry;
      keepDraft?: boolean;
      settleLive?: boolean;
      now?: boolean;
      previousStatus?: string;
    } = {},
  ) => {
    stopRequestedRef.current = false;
    const entry = options.entry ?? userEntry(text, picked, { plan });
    const previousStatus = options.previousStatus ?? statusRef.current;
    const startsDraft = isDraftTaskStatus(previousStatus);
    if (startsDraft) {
      draftSentRef.current = true;
      statusRef.current = "running";
      setDraftMessage(text);
    }
    if (!options.keepDraft) {
      setDraft("");
      setFiles([]);
      setMentions([]);
      setQuotes([]);
    }
    answeredQuestionRef.current = question?.requestId ?? answeredQuestionRef.current;
    setQuestion(null);
    setEntries((previous) => {
      let base = previous;
      if (options.settleLive) {
        base = withLatestAssistant(base, (assistant) =>
          assistant.live && !assistant.finalized
            ? settleAssistant(assistant, "aborted")
            : assistant,
        );
      }
      const folded = applyTaskPreviewMessage(base, {
        text,
        attachments: entry.attachments,
      });
      const addedUser =
        folded.filter((item) => item.kind === "user").length >
        base.filter((item) => item.kind === "user").length;
      if (!addedUser) {
        const last = folded[folded.length - 1];
        if (last?.kind === "assistant" && last.live && !last.finalized) {
          return folded;
        }
        return [...folded, newAssistant()];
      }
      const next = [...folded];
      next[next.length - 1] = entry;
      return [...next, newAssistant()];
    });
    pinFollow();
    scheduleFollow();
    setPayload((current) =>
      current ? { ...current, task: { ...current.task, status: "running" } } : current,
    );
    transport
      .sendTaskMessage(taskId, text, picked, refs, options.now ?? false, plan)
      .then(
        () => {
          if (!startsDraft) return;
          onDraftStartedRef.current?.(taskId);
          if (mountedRef.current) void refreshStartedDraft();
        },
        (reason) => {
          if (startsDraft) setDraftMessage("");
          const raw = (reason as Error)?.message || String(reason);
          const message = raw
            ? tRef.current("task.sendFailed", { message: raw })
            : tRef.current("task.sendFailedUnknown");
          setEntries((previous) =>
            withLatestAssistant(previous, (assistant) =>
              settleAssistant({ ...assistant, error: message }, "error"),
            ),
          );
          // A failed send keeps the draft so the user can retry without retyping.
          setDraft((current) => (current ? current : text));
          setFiles((current) => (current.length > 0 ? current : picked));
          setMentions((current) => (current.length > 0 ? current : refs));
          setPayload((current) =>
            current && current.task.status === "running"
              ? { ...current, task: { ...current.task, status: previousStatus } }
              : current,
          );
        },
      );
  };

  const interjectQueue = () => {
    if (!running || queueRef.current.length === 0) return;
    const pending = queueRef.current;
    commitQueue([]);
    const rows = pending.map((message) =>
      userEntry(message.text, message.files, {
        id: message.id,
        timestamp: message.createdAt,
        plan: message.plan,
      }),
    );
    setEntries((previous) => {
      const base = withLatestAssistant(previous, (assistant) =>
        assistant.live && !assistant.finalized
          ? settleAssistant(assistant, "aborted")
          : assistant,
      );
      return [...base, ...rows, newAssistant()];
    });
    pinFollow();
    scheduleFollow();
    answeredQuestionRef.current = question?.requestId ?? answeredQuestionRef.current;
    setQuestion(null);
    setPayload((current) =>
      current ? { ...current, task: { ...current.task, status: "running" } } : current,
    );
    void transport
      .sendTaskMessages(
        taskId,
        pending.map((message) => ({
          text: message.text,
          files: message.files,
          mentions: message.mentions,
          plan: message.plan ?? false,
        })),
        true,
      )
      .catch(() => {
        const failedIds = new Set(pending.map((message) => message.id));
        setEntries((previous) =>
          previous.filter((entry) => !failedIds.has(entry.id)),
        );
        commitQueue([...pending, ...queueRef.current]);
      });
  };

  const sendQueued = (id: string) => {
    const message = queueRef.current.find((item) => item.id === id);
    if (!message) return;
    commitQueue(queueRef.current.filter((item) => item.id !== id));
    const entry = userEntry(message.text, message.files, {
      id: message.id,
      timestamp: message.createdAt,
      plan: message.plan,
    });
    sendMessage(message.text, message.files, message.mentions, message.plan ?? false, {
      entry,
      keepDraft: true,
      settleLive: running,
      now: running,
    });
  };

  // Send the next queued message once the worker settles back to idle. A
  // manual stop keeps the queue parked because status never returns idle until
  // the user resumes.
  const flushQueuedRef = useRef<() => void>(() => {});
  flushQueuedRef.current = () => {
    const [next, ...rest] = queueRef.current;
    if (!next) return;
    commitQueue(rest);
    const entry = userEntry(next.text, next.files, {
      id: next.id,
      timestamp: next.createdAt,
      plan: next.plan,
    });
    sendMessage(next.text, next.files, next.mentions, next.plan ?? false, {
      entry,
      keepDraft: true,
      settleLive: false,
      now: false,
    });
  };
  useEffect(() => {
    if (
      wasRunningRef.current &&
      !running &&
      !stopRequestedRef.current &&
      queueRef.current.length > 0
    ) {
      flushQueuedRef.current();
    }
    wasRunningRef.current = running;
  }, [running]);

  const deliver = (
    text: string,
    picked: File[],
    refs: WorkspaceMention[],
    alternate: boolean,
    plan = false,
  ) => {
    if (!text && picked.length === 0 && refs.length === 0) {
      if (!running && queueRef.current.length > 0) flushQueuedRef.current();
      return;
    }
    if (running) {
      if (question) {
        // Typing while the question card is open wakes the parked worker with
        // an ignored answer and delivers this message right away.
        sendMessage(text, picked, refs, plan, {
          settleLive: true,
          now: true,
        });
        return;
      }
      if (alternate && queueRef.current.length > 0) {
        if (text || picked.length > 0 || refs.length > 0) {
          enqueue(text, picked, refs, plan);
        }
        interjectQueue();
        return;
      }
      const mode = alternate ? (busySend === "queue" ? "now" : "queue") : busySend;
      if (mode === "now") {
        sendMessage(text, picked, refs, plan, {
          settleLive: true,
          now: true,
        });
        return;
      }
      enqueue(text, picked, refs, plan);
      return;
    }
    sendMessage(text, picked, refs, plan, { now: false, settleLive: false });
  };

  const submit = (alternate = false, override?: string) => {
    const text = override ?? draft;
    const command = parseModeCommand(text);
    if (command) {
      setDraft("");
      setMentions([]);
      if (!command.text.trim()) {
        if (planMode.active === command.active) {
          setFocusSignal((value) => value + 1);
          return;
        }
        void changeTaskMode(command.active);
        setFocusSignal((value) => value + 1);
        return;
      }
      const picked = files;
      const prefixedQuotes = quotes;
      setQuotes([]);
      setFiles([]);
      void (async () => {
        if (planMode.active !== command.active) {
          await changeTaskMode(command.active);
        }
        const extracted = extractDraft(command.text, mentions);
        deliver(
          formatBodyWithQuotes(prefixedQuotes, extracted.text),
          picked,
          extracted.mentions,
          alternate,
          command.active,
        );
      })();
      return;
    }

    const extracted = extractDraft(text, mentions);
    const quotedText = formatBodyWithQuotes(quotes, extracted.text);
    const picked = files;
    const compact = parseCompactCommand(text);
    if (compact) {
      setDraft("");
      setMentions([]);
      setQuotes([]);
      setFocusSignal((value) => value + 1);
      if (compact.usage) {
        setEntries((previous) => [
          ...previous,
          compactErrorEntry(tRef.current("composer.compactUsage")),
        ]);
        return;
      }
      void transport
        .compactTask(taskId)
        .then((result) => {
          if (!result.jobId) return;
          const job: CompactionJobView = {
            id: result.jobId,
            sessionId: sessionIdRef.current ?? undefined,
            source: "manual",
            trigger: "manual",
            status: result.status,
          };
          setEntries((previous) =>
            applyCompactJob(previous, job, undefined, latestAssistantIndex(previous)),
          );
        })
        .catch((reason) => {
          const raw = (reason as Error)?.message || String(reason);
          const message = compactCommandError(tRef.current, raw);
          setEntries((previous) => [...previous, compactErrorEntry(message)]);
        });
      return;
    }

    const pendingMode = modeRequestRef.current;
    if (pendingMode) {
      void pendingMode.finally(() =>
        deliver(quotedText, picked, extracted.mentions, alternate),
      );
      return;
    }
    deliver(quotedText, picked, extracted.mentions, alternate);
  };

  const stop = () => {
    const subAgentId =
      (subAgent?.id ?? payload?.task.subAgentId) ||
      (fromDraft ? listCard?.subAgentId : undefined);
    if (!subAgentId) return;
    stopRequestedRef.current = true;
    setQuestion(null);
    setPlanReview(null);
    commitLiveStream(settleLiveMeter(liveStreamRef.current));
    setPayload((current) =>
      current
        ? {
            ...current,
            task: { ...current.task, status: "interrupted" },
            pendingQuestion: undefined,
          }
        : current,
    );
    setEntries((previous) => settleLiveAssistants(previous, "aborted"));
    void transport.interruptSubagent(subAgentId, { mode: "stop" }).catch(() => {
      // The task may already have settled.
    });
  };

  const answerQuestion = (answers: QuestionAnswer[]) => {
    const request = question;
    if (!request || answeredQuestionRef.current === request.requestId) return;
    answeredQuestionRef.current = request.requestId;
    setQuestion(null);
    setFocusSignal((value) => value + 1);
    setEntries((previous) =>
      withLatestAssistant(previous, (assistant) =>
        settleQuestionAsk(assistant, answers),
      ),
    );
    transport.answerQuestion(request.requestId, answers).catch(() => {
      // The run may have been aborted; nothing else to announce.
    });
  };

  const cancelQuestion = () => {
    const request = question;
    if (!request || answeredQuestionRef.current === request.requestId) return;
    answeredQuestionRef.current = request.requestId;
    setQuestion(null);
    setFocusSignal((value) => value + 1);
    setEntries((previous) =>
      withLatestAssistant(previous, (assistant) =>
        settleQuestionAsk(assistant, null),
      ),
    );
    transport.cancelQuestion(request.requestId).catch(() => {
      // The run may have been aborted; nothing else to announce.
    });
  };

  const answerPlanReview = (approved: boolean, feedback?: string) => {
    const request = planReview;
    if (!request) return;
    setPlanReview(null);
    setPlanMode((current) => ({
      active: approved ? false : current.active,
      pending: false,
    }));
    transport.answerPlanReview(request.requestId, approved, feedback).catch(() => {
      setPlanReview((current) => current ?? request);
    });
  };

  const jumpToRound = (id: string) => {
    const node = scrollRef.current?.querySelector(
      `[data-entry-id="${CSS.escape(id)}"]`,
    );
    if (!(node instanceof HTMLElement)) return;
    releaseFollow();
    node.scrollIntoView({ block: "start", behavior: "smooth" });
  };

  const editQueued = useCallback(
    (id: string, text: string) => {
      const target = queueRef.current.find((item) => item.id === id);
      if (!target) return;
      if (!text && target.files.length === 0) {
        commitQueue(queueRef.current.filter((item) => item.id !== id));
        return;
      }
      commitQueue(
        queueRef.current.map((item) =>
          item.id === id ? { ...item, text } : item,
        ),
      );
    },
    [commitQueue],
  );

  const removeQueued = useCallback(
    (id: string) => {
      commitQueue(queueRef.current.filter((item) => item.id !== id));
    },
    [commitQueue],
  );

  const todoToggle = hasTodos ? (
    <button
      type="button"
      className="settings-trigger"
      aria-label={
        todoSidebarOpen
          ? t("todolist.hideSidebar")
          : t("todolist.showSidebar")
      }
      title={
        todoSidebarOpen
          ? t("todolist.hideSidebar")
          : t("todolist.showSidebar")
      }
      aria-expanded={todoSidebarOpen}
      aria-controls={todoSidebarOpen ? "todo-sidebar" : undefined}
      onClick={() => {
        setTodoSidebarOpen((open) => {
          const next = !open;
          saveTodoSidebarOpen(next);
          return next;
        });
      }}
    >
      {todoSidebarOpen ? (
        <PanelLeftClose size={15} strokeWidth={1.5} aria-hidden="true" />
      ) : (
        <PanelLeft size={15} strokeWidth={1.5} aria-hidden="true" />
      )}
    </button>
  ) : null;

  const libraryAction = onOpenLibrary && deliveryCount > 0 ? (
    <button
      type="button"
      className="attachment-preview-action task-preview-library"
      onClick={() => onOpenLibrary(taskId)}
    >
      {t("task.viewDeliveries")}
    </button>
  ) : null;

  const paneStatus = status || hint?.status;
  const draftTitle = fromDraft
    ? draftPaneTitle(paneStatus ?? "", {
        hint,
        card: listCard,
        task,
        sent: draftMessage,
      })
    : null;
  const paneTitle = draftTitle
    ? taskRowTitle(taskId, draftTitle.task, draftTitle.title)
    : taskRowTitle(
        taskId,
        task?.task ?? hint?.task ?? "",
        hint?.title ?? payload?.summary?.title,
      );
  const paneAgent =
    subAgent?.name || hint?.subAgentName || (fromDraft ? listCard?.subAgentName : "");
  const draftHint = (
    <div className="task-preview-draft">
      <MessageSquarePlus size={22} strokeWidth={1.5} aria-hidden="true" />
      <p>{t("task.draftHint")}</p>
    </div>
  );

  const card = (
      <div
        ref={dialogRef}
        className={
          pane
            ? "attachment-preview-card task-preview-card task-preview-pane"
            : "attachment-preview-card task-preview-card"
        }
        role={pane ? "region" : "dialog"}
        aria-modal={pane ? undefined : "true"}
        aria-label={t("task.previewTitle", { id: taskId })}
      >
        {pane ? (
          <header ref={headerRef} className="chat-overlay-header">
            <div className="task-preview-brand">
              <h1 className="attachment-preview-title" title={paneTitle}>
                {paneTitle}
              </h1>
              {paneAgent ? (
                <span className="chat-header-agent" title={paneAgent}>
                  {paneAgent}
                </span>
              ) : null}
              {paneStatus ? (
                <span className="task-preview-status" data-status={paneStatus}>
                  {modeLabel(t, paneStatus)}
                </span>
              ) : null}
            </div>
            {todoToggle}
            {libraryAction}
          </header>
        ) : (
        <header className="attachment-preview-head task-preview-head">
          <div className="task-preview-brand">
            <span className="attachment-preview-title task-preview-title">
              <span className="task-preview-agent">
                {subAgent?.name || t("task.subAgent")}
              </span>
              <span className="task-preview-title-sep" aria-hidden="true">
                ·
              </span>
              <span>{t("task.previewTitle", { id: taskId })}</span>
              {status ? (
                <span className="task-preview-status" data-status={status}>
                  {modeLabel(t, status)}
                </span>
              ) : null}
            </span>
            {todoToggle}
          </div>
          {libraryAction}
          <button
            type="button"
            className="attachment-preview-close"
            aria-label={t("common.close")}
            title={t("common.close")}
            onClick={onClose}
          >
            <X size={15} strokeWidth={1.9} aria-hidden="true" />
          </button>
        </header>
        )}

        <div className="task-preview-split">
          {showTodoSidebar ? <TodoSidebar todos={todos} /> : null}
          <div className="task-preview-main">
            <div ref={viewportRef} className="chat-viewport">
          <div
            className="attachment-preview-body task-preview-body"
            ref={scrollRef}
            onScroll={handleScroll}
          >
            {error ? (
              <div className="attachment-preview-note task-preview-note">{error}</div>
            ) : null}
            <TranscriptPreferencesProvider
              value={{
                transcriptView: presentationPolicy.mode,
                collapseTiming: presentationPolicy.collapseTiming,
                foldedReplies: "final",
                codeBlockCollapsed,
              }}
            >
              <div className="task-preview-transcript" ref={messagesRef}>
                {!full && !error ? (
                  // A draft has no transcript to wait for.
                  isDraft ? (
                    draftHint
                  ) : fromDraft && transcript ? (
                    transcript
                  ) : (
                    <TranscriptSkeleton label={t("task.loading")} />
                  )
                ) : full ? (
                  transcript ??
                  (isDraft ? (
                    draftHint
                  ) : (
                    <div className="attachment-preview-note">
                      {t("task.noTranscript")}
                    </div>
                  ))
                ) : null}
                {retry ? (
                  <div className="attachment-preview-note task-preview-retry">
                    {t("task.retryingDetail", {
                      attempt: retry.attempt,
                      max: retry.maxAttempts,
                    })}
                  </div>
                ) : null}
              </div>
            </TranscriptPreferencesProvider>
          </div>
          <TurnRail
            entries={entries}
            scrollRef={scrollRef}
            onJump={jumpToRound}
          />
              {showBack ? (
                <div className="back-bottom">
                  <button
                    type="button"
                    aria-label={t("app.backToBottom")}
                    onClick={backToBottom}
                  >
                    <ArrowDown size={16} strokeWidth={1.75} aria-hidden="true" />
                  </button>
                </div>
              ) : null}
            </div>

            <div
              ref={composerRef}
              className={pane ? "task-preview-composer chat-overlay-footer" : "task-preview-composer"}
            >
          {deleted ? (
            <div className="attachment-preview-note task-preview-note">
              {t("task.agentDeleted")}
            </div>
          ) : (
            <Composer
              running={running}
              value={draft}
              files={files}
              mentions={mentions}
              quotes={quotes}
              queue={queue}
              busySend={busySend}
              skills={skills}
              stats={stats}
              live={liveStream}
              onChange={setDraft}
              onFilesChange={setFiles}
              onMentionsChange={setMentions}
              onQuotesChange={setQuotes}
              onQueueEdit={editQueued}
              onQueueRemove={removeQueued}
              onQueueSend={sendQueued}
              onSend={submit}
              onStop={stop}
              focusSignal={focusSignal}
              approval={approval}
              pendingApproval={pendingApproval}
              onAnswerApproval={onAnswerApproval}
              planReview={planReview}
              onAnswerPlanReview={answerPlanReview}
              question={question}
              onAnswerQuestion={answerQuestion}
              onCancelQuestion={cancelQuestion}
              planActive={planMode.active}
              onEnterPlan={() => void changeTaskMode(true)}
              onExitPlan={() => void changeTaskMode(false)}
              inputId={`task-input-${taskId}`}
              sendButtonId={`task-send-${taskId}`}
              placeholder={t("task.composerPlaceholder", {
                name: subAgent?.name || t("task.subAgent"),
              })}
              enableSkills
              scope="task"
              autoAsrSend={autoAsrSend}
            />
          )}
            </div>
          </div>
        </div>
        <CitationPanelHost />
      </div>
  );

  const tree = (
    <CitationSourcesProvider sessionKey={`task-${taskId}`}>
      {card}
    </CitationSourcesProvider>
  );

  if (pane) return tree;

  return createPortal(
    <div
      className="attachment-preview-overlay"
      onMouseDown={(event) => {
        if (event.target === event.currentTarget) onClose();
      }}
    >
      {tree}
    </div>,
    dialogPortalTarget(),
  );
}
