import {
  useCallback,
  useEffect,
  useLayoutEffect,
  useMemo,
  useReducer,
  useRef,
  useState,
  useSyncExternalStore,
  type MouseEvent as ReactMouseEvent,
} from "react";
import type { AppOpenRecord } from "./types";
import { invoke } from "@tauri-apps/api/core";
import { getCurrentWindow } from "@tauri-apps/api/window";
import {
  ArrowDown,
  LayoutGrid,
  PanelLeft,
  PanelLeftClose,
  PanelRight,
  PanelRightClose,
  Settings,
} from "lucide-react";
import { playTtsClip } from "./lib/ttsPlayer";
import { setOpenAppHandler, transport } from "./transport";
import * as desktop from "./desktopBridge";
import { connectionsOpenAfterReadyChange } from "./connectionLayer";
import {
  EMPTY_RESOURCE_LOAD_STATE,
  PageLoadController,
  type PageResourceState,
} from "./pageLoader";
import {
  addGenerationListener,
  connectionAllowsChat,
  connectionChromeIdentity,
  connectionIdentityEqual,
  connectionSourceCopy,
  type NodeConnection,
} from "./connection";
import { ConnectionPanel, type LanReauthRequest } from "./components/ConnectionPanel";
import { HarnessError } from "./harnessClient";
import { forgetStoredLanNode } from "./lanNodes";
import {
  getSidecarConnectionState,
  initSidecarBridge,
  subscribeSidecarConnectionState,
} from "./sidecarConnection";
import { armSplashWatchdog, dismissSplash } from "./lib/splash";
import { resolveProviderModels } from "./components/models/providerCatalog";
import {
  historyToEntries,
  taskCardsFromDetails,
  workspaceChangesFromRecord,
} from "./history";
import type {
  ApprovalAsk,
  AssistantEntry,
  ChatEvent,
  CompactionJobView,
  Entry,
  PlanModeState,
  PlanReviewAsk,
  QuestionAnswer,
  QuestionAsk,
  ScheduleRecord,
  SessionStats,
  SettingsView,
  SkillInfo,
  TaskCard,
  UserEntry,
  WorkspaceMention,
} from "./types";
import { extractDraft } from "./mentions";
import { addContextUsage } from "./metrics";
import { formatBodyWithQuotes } from "./quotes";
import { parseCompactCommand, parseModeCommand } from "./skills";
import { AssistantView } from "./components/AssistantView";
import { AppPane } from "./components/AppPane";
import { FilePreview } from "./components/FilePreview";
import { PreviewPaneProvider } from "./lib/previewPaneContext";
import {
  DEFAULT_PREVIEW_MODE,
  EMPTY_PREVIEW_PANE,
  adjacentPaneTabId,
  isPreviewTabId,
  normalizePreviewMode,
  previewPaneReducer,
  type PreviewMode,
  type PreviewSource,
} from "./lib/previewPane";
import { AppsLaunchpad } from "./components/AppsLaunchpad";
import { Composer } from "./components/Composer";
import { CuaFloatLayer } from "./components/CuaFloatLayer";
import { QuoteSelection } from "./components/QuoteSelection";
import { persistHostAppearance } from "./lib/hostAppearance";
import { autoStartVoiceModels } from "./lib/voiceAutoStart";
import {
  loadVoicePrefs,
  subscribeVoicePrefs,
  voicePrefsAutoTts,
} from "./lib/voicePrefs";
import { detectChatFontSize } from "./lib/chatFont";
import { detectPalette } from "./lib/palettes";
import { detectTheme } from "./lib/theme";
import { detectLocale } from "./locale/translate";
import { useLocale } from "./lib/locale";
import { TranscriptSkeleton } from "./lib/skeleton";
import {
  applyTaskListEvent,
  detectTaskSidebarOpen,
  mergeTaskCards,
  patchTaskCard,
  refreshStartedTaskCard,
  saveTaskSidebarOpen,
} from "./lib/taskList";
import { createDraftTaskTracker } from "./lib/draftTasks";
import { sidebarOverlayActive } from "./lib/taskSidebarMotion";
import { toast } from "./lib/toast";
import {
  appendUniqueAttachment,
  ingestTaskAttachment,
} from "./lib/taskAttachmentSink";
import { takeScreenshotCrop } from "./lib/screenshot";
import {
  DEFAULT_COLLAPSE_TIMING,
  DEFAULT_FOLDED_REPLIES,
  DEFAULT_TRANSCRIPT_VIEW_MODE,
  normalizeCodeBlockCollapsed,
  normalizeCollapseTiming,
  normalizeFoldedReplies,
  normalizeTranscriptView,
} from "./lib/presentation";
import type {
  CollapseTiming,
  FoldedReplies,
  TranscriptViewMode,
} from "./lib/presentation";
import { TranscriptPreferencesProvider } from "./lib/presentation-context";
import {
  applyCompactJob,
  compactCommandError,
  compactJobErrorMessage,
  normalizeCompactRows,
} from "./lib/compactJob";
import { CompactRow, ReminderRow, UserRow } from "./components/UserRow";
import { TaskSidebar } from "./components/TaskSidebar";
import { TaskSidebarHost } from "./components/TaskSidebarHost";
import { TurnRail } from "./components/TurnRail";
import { QueuePanel, type QueuedMessage } from "./components/QueuePanel";
import { SettingsDialog, type SettingsSection } from "./components/SettingsDialog";
import { DesktopSessionController } from "./desktopSession";
import { TaskPreview } from "./components/TaskPreview";
import type { ApprovalPending } from "./components/ApprovalCard";
import { chatComposerDraftKey } from "./lib/composerDraft";
import { taskCardHint, type TaskPreviewHint } from "./lib/taskPreview";
import { TaskViewProvider, type TaskViewOpen } from "./lib/taskView";
import { taskRowTitle } from "./lib/taskTitle";
import {
  approvalCardFor,
  approvalPendingCopy,
  pendingOpenTaskId,
  routeApproval,
} from "./lib/approvalSurface";
import { useComposerDraft } from "./lib/useComposerDraft";
import { useFollowScroll } from "./lib/useFollowScroll";
import { attachmentRefsFromFiles } from "./lib/localAttachment";
import { BrandMark } from "./brand/BrandMark";
import {
  EMPTY_APP_PLATFORM_STATE,
  acceptTasksFocusSeq,
  appErrorMessage,
  appOpenRecordForEvent,
  appPlatformReducer,
  appProxyErrorReasonKey,
  applyAppActivity,
  beginPendingAppOpen,
  cancelPendingAppOpens,
  clearAppActivity,
  consumePendingAppOpenEvent,
  createAppInstanceId,
  devTaskIds,
  emptyTasksFocusSeqState,
  planWorkerAppOpenTicket,
  normalizeAppMessageRecord,
  pendingAppOpenForRpc,
  planAppOpen,
  prunePendingAppOpens,
  resolveNodeAppUrl,
  settlePendingAppOpenRpc,
  shouldUseDesktopAppProxy,
  type AppActivityCache,
  type AppProxyBinding,
  type PendingAppOpen,
  type TasksOpenTaskPreview,
} from "./apps";
import {
  addAppMessageEntry,
  addPlanCard,
  addPresentedFiles,
  addTaskCard,
  addWorkspaceChanges,
  appendText,
  appendThinking,
  applyContextUsage,
  applyDoneUsage,
  applyLiveSnapshot,
  applySubagent,
  applyTodo,
  applyUserEvent,
  assistantSteps,
  assistantText,
  bindQuestionAsk,
  dismissApproval,
  absorbTrailingReportOnly,
  applyTaskReportEvent,
  dropEmptyLiveAssistants,
  finishThinking,
  jobToolStep,
  liveAssistantIndex,
  newAssistant,
  settleAssistant,
  settleLiveAssistants,
  pushInject,
  settleQuestionAsk,
  settleSubagent,
  startThinking,
  startTool,
  startTurn,
  uid,
  updateTaskCard,
  updateTool,
  withLatestAssistant,
  withLiveAssistant,
} from "./turns";
import { planCardFromDetails } from "./plan";
import { presentedFromDetails } from "./present";
import { citationsFromDetails, mergeCitations } from "./citations";
import {
  CitationPanelHost,
  CitationSourcesProvider,
} from "./components/CitationSources";
import {
  EMPTY_LIVE_STREAM,
  EMPTY_SESSION_STATS,
  clearLiveMeter,
  foldDoneStats,
  foldSessionStats,
  hasTokenUsage,
  pushLiveDelta,
  settleLiveMeter,
  type LiveStreamState,
} from "./session-stats";

function addCard(assistant: AssistantEntry, schedule: ScheduleRecord): AssistantEntry {
  const index = assistant.cards.findIndex((value) => value.id === schedule.id);
  if (index === -1) return { ...assistant, cards: [...assistant.cards, schedule] };
  const cards = [...assistant.cards];
  cards[index] = schedule;
  return { ...assistant, cards };
}

function scheduleFromDetails(
  details: Record<string, unknown> | null | undefined,
  toolName: string,
): ScheduleRecord | null {
  if (toolName !== "schedule_create" && toolName !== "schedule_edit") return null;
  if (!details) return null;
  const schedule = details.schedule as ScheduleRecord | undefined;
  if (schedule) return schedule;
  const schedules = details.schedules as ScheduleRecord[] | undefined;
  if (schedules && schedules.length === 1) return schedules[0];
  return null;
}

/** Apply a live task update to whichever assistant turn owns that task card. */
function updateTaskCardEntry(
  entries: Entry[],
  taskId: number,
  patch: Parameters<typeof updateTaskCard>[2],
): Entry[] {
  const next = [...entries];
  for (let index = next.length - 1; index >= 0; index -= 1) {
    const entry = next[index];
    if (entry.kind !== "assistant") continue;
    const updated = updateTaskCard(entry, taskId, patch);
    if (updated !== entry) {
      next[index] = updated;
      return next;
    }
  }
  return entries;
}

/** Apply a subagent event to the assistant row that owns its delegation card. */
function updateSubagentEntry(
  entries: Entry[],
  agent: Record<string, unknown>,
  apply: (assistant: AssistantEntry, agent: Record<string, unknown>) => AssistantEntry,
): Entry[] {
  const next = [...entries];
  for (let index = next.length - 1; index >= 0; index -= 1) {
    const entry = next[index];
    if (entry.kind !== "assistant") continue;
    const updated = apply(entry, agent);
    if (updated !== entry) {
      next[index] = updated;
      return next;
    }
  }
  return entries;
}

function mergeSchedule(list: ScheduleRecord[], schedule: ScheduleRecord): ScheduleRecord[] {
  const index = list.findIndex((value) => value.id === schedule.id);
  if (index === -1) return [...list, schedule];
  const next = [...list];
  next[index] = schedule;
  return next;
}

/** Paint one outgoing user row; queued messages use their original id/time. */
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

/** A `/compact` failure or usage note rendered in place of the fold row. */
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

const SUGGESTION_KEYS = [
  "suggestion.reminder",
  "suggestion.workspace",
  "suggestion.readme",
];

const dragRegion = transport.isTauri
  ? ({ "data-tauri-drag-region": "deep" } as const)
  : {};

function onTopbarDoubleClick(event: ReactMouseEvent) {
  if (!transport.isTauri) return;
  if (event.button !== 0) return;
  if (
    event.target instanceof Element &&
    event.target.closest("button, a, input, textarea, select")
  ) {
    return;
  }
  event.preventDefault();
  void invoke("desktop_toggle_zoom_fill");
}

type BusySend = "queue" | "now";

function normalizeBusySend(value: string | undefined | null): BusySend {
  return value === "now" ? "now" : "queue";
}

/** Keep two viewports of already-rendered history above the fold so a JSONL
 * reread finishes before the user can scroll into empty space. */
function needsOlderBuffer(node: HTMLElement): boolean {
  return node.scrollTop < node.clientHeight * 2;
}

/** Close the live turn so a queued message can appear below its output. */
function closeLiveTurn(assistant: AssistantEntry): AssistantEntry {
  if (!assistantText(assistant).trim() && assistantSteps(assistant).length === 0) {
    return assistant;
  }
  return settleAssistant(
    assistant,
    assistant.error ? "error" : "stop",
  );
}

function resolveAppRecord(record: AppOpenRecord): AppOpenRecord {
  const origin = transport.getConnection()?.origin;
  const url = resolveNodeAppUrl(record.url, origin);
  if (record.launch_url === undefined) {
    return url ? { ...record, url } : record;
  }
  const launchUrl = resolveNodeAppUrl(record.launch_url, origin);
  return {
    ...record,
    ...(url ? { url } : {}),
    ...(launchUrl ? { launch_url: launchUrl } : {}),
  };
}

export default function App() {
  const { t, locale } = useLocale();
  const [connection, setConnection] = useState<NodeConnection | null>(
    transport.getConnection(),
  );
  const [generation, setGeneration] = useState(() =>
    transport.getConnectionGeneration(),
  );
  const [connectionsOpen, setConnectionsOpen] = useState(false);
  const [connectionError, setConnectionError] = useState<string | null>(null);
  const [desktopSession] = useState(() => new DesktopSessionController());
  const sessionState = useSyncExternalStore(
    desktopSession.subscribe,
    desktopSession.getSnapshot,
  );
  const [settingsSection, setSettingsSection] = useState<SettingsSection>("appearance");
  const [lanReauth, setLanReauth] = useState<LanReauthRequest | null>(null);
  const [sseStatus, setSseStatus] = useState<
    "idle" | "open" | "reconnecting" | "unauthorized" | "forbidden"
  >("idle");
  const connectionReady = connectionAllowsChat(connection);
  // Entering the unconnected login gate always closes any overlay layer
  // (logout or an account device disconnect) so only one full-screen login
  // is shown. While ready, overlay open/close behavior is unchanged.
  useEffect(() => {
    setConnectionsOpen((open) => connectionsOpenAfterReadyChange(connectionReady, open));
  }, [connectionReady]);
  const capabilities = useMemo(
    () => transport.capabilities(),
    [connection],
  );
  const [entries, setEntries] = useState<Entry[]>([]);
  const [schedules, setSchedules] = useState<ScheduleRecord[]>([]);
  const [sessionStats, setSessionStats] = useState<SessionStats>(EMPTY_SESSION_STATS);
  const [liveStream, setLiveStream] = useState<LiveStreamState>(EMPTY_LIVE_STREAM);
  const liveStreamRef = useRef<LiveStreamState>(EMPTY_LIVE_STREAM);
  const commitLiveStream = useCallback((next: LiveStreamState) => {
    liveStreamRef.current = next;
    setLiveStream(next);
  }, []);
  const [draft, setDraft] = useState("");
  const [files, setFiles] = useState<File[]>([]);
  const [mentions, setMentions] = useState<WorkspaceMention[]>([]);
  const [quotes, setQuotes] = useState<string[]>([]);
  useComposerDraft({
    storageKey:
      connectionReady && connection?.id
        ? chatComposerDraftKey(connection.id)
        : null,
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
  const [sidebarTasks, setSidebarTasks] = useState<TaskCard[]>([]);
  const [sidebarTotal, setSidebarTotal] = useState(0);
  const [sidebarHasMore, setSidebarHasMore] = useState(false);
  const [sidebarLoading, setSidebarLoading] = useState(false);
  const [sidebarLoadingOlder, setSidebarLoadingOlder] = useState(false);
  const [taskSidebarOpen, setTaskSidebarOpen] = useState(detectTaskSidebarOpen);
  const [draftTasks] = useState(() =>
    createDraftTaskTracker({
      fetchPage: (beforeId, signal) => transport.taskList(beforeId, { signal }),
      onRefreshed: (card) =>
        setSidebarTasks((previous) => refreshStartedTaskCard(previous, card)),
    }),
  );
  const [taskFocusRequest, setTaskFocusRequest] = useState(0);
  const [running, setRunning] = useState(false);
  const [historyState, setHistoryState] = useState<PageResourceState>(
    EMPTY_RESOURCE_LOAD_STATE,
  );
  const loaded = historyState.loaded;
  const [now, setNow] = useState(() => Date.now());
  const [focusSignal, setFocusSignal] = useState(0);
  const [settingsOpen, setSettingsOpen] = useState(false);
  const openSettings = useCallback((section: SettingsSection = "appearance") => {
    setSettingsSection(section);
    setSettingsOpen(true);
  }, []);
  const openAuthSettings = useCallback(() => {
    setConnectionsOpen(false);
    openSettings("auth");
  }, [openSettings]);
  const [appPlatform, dispatchApps] = useReducer(
    appPlatformReducer,
    EMPTY_APP_PLATFORM_STATE,
  );
  const [previewPane, dispatchPreview] = useReducer(
    previewPaneReducer,
    EMPTY_PREVIEW_PANE,
  );
  const previewPaneRef = useRef(previewPane);
  previewPaneRef.current = previewPane;
  // Pending user open/refresh RPCs. RPC completion and the matching SSE event
  // are tracked independently so either order reuses the same preallocated
  // instanceId; cancelled tombstones swallow late responses after a tab close
  // or node switch.
  const pendingAppOpensRef = useRef<PendingAppOpen[]>([]);
  const appLaunchSeqRef = useRef(0);
  const closedAppTabsRef = useRef<Set<string>>(new Set());
  const appPlatformRef = useRef(appPlatform);
  appPlatformRef.current = appPlatform;
  const [appActivity, setAppActivity] = useState<
    Record<string, AppActivityCache>
  >({});
  const [launchpadOpen, setLaunchpadOpen] = useState(false);
  // Right app workspace visibility (session-only). Hidden keeps every iframe
  // and runtime alive; opening an app again expands the pane.
  const [appPaneVisible, setAppPaneVisible] = useState(true);
  const [appsState, setAppsState] = useState<PageResourceState>(
    EMPTY_RESOURCE_LOAD_STATE,
  );
  const [appsActionError, setAppsActionError] = useState<string | null>(null);
  const [subscriptionError, setSubscriptionError] = useState<string | null>(null);
  // Host-level task conversation shown in the chat pane (sidebar, cards,
  // mentions, and the built-in Tasks app). Null = main-agent transcript.
  const [taskView, setTaskView] = useState<TaskViewOpen | null>(null);
  // Cross-built-in navigation requests validated by AppPane from trusted
  // iframes: Library -> Knowledge import and Tasks -> Library filtered files.
  const [knowledgeImportRequest, setKnowledgeImportRequest] = useState<{
    artifactId: string;
    nonce: number;
  } | null>(null);
  const [libraryTaskRequest, setLibraryTaskRequest] = useState<{
    taskId: number;
    nonce: number;
  } | null>(null);
  const appNavigationNonceRef = useRef(0);
  // Highest accepted focus sequence per Tasks run, keyed by the in-memory run
  // URL. Never logged or persisted; a stop/restart URL change resets it.
  const tasksFocusSeqRef = useRef(emptyTasksFocusSeqState());
  const openTask = useCallback((taskId: number, hint?: TaskPreviewHint) => {
    setTaskView({ taskId, hint });
  }, []);
  const closeTask = useCallback(() => {
    setTaskView(null);
  }, []);
  const handleOpenTaskPreview = useCallback(
    (preview: TasksOpenTaskPreview & { recordUrl: string }) => {
      if (preview.focusSeq !== undefined) {
        const next = acceptTasksFocusSeq(
          tasksFocusSeqRef.current,
          preview.recordUrl,
          preview.focusSeq,
        );
        tasksFocusSeqRef.current = next.state;
        if (!next.accepted) return;
      }
      openTask(preview.taskId);
    },
    [openTask],
  );
  const [busySend, setBusySend] = useState<BusySend>("queue");
  const [transcriptView, setTranscriptView] = useState<TranscriptViewMode>(
    DEFAULT_TRANSCRIPT_VIEW_MODE,
  );
  const [collapseTiming, setCollapseTiming] = useState<CollapseTiming>(
    DEFAULT_COLLAPSE_TIMING,
  );
  const [foldedReplies, setFoldedReplies] = useState<FoldedReplies>(
    DEFAULT_FOLDED_REPLIES,
  );
  const [codeBlockCollapsed, setCodeBlockCollapsed] = useState(
    normalizeCodeBlockCollapsed(undefined),
  );
  const [previewMode, setPreviewMode] = useState<PreviewMode>(DEFAULT_PREVIEW_MODE);
  const voicePrefs = useSyncExternalStore(
    subscribeVoicePrefs,
    loadVoicePrefs,
    loadVoicePrefs,
  );
  const autoTts = voicePrefsAutoTts(voicePrefs);
  const autoAsrSend = voicePrefs.autoAsrSend;
  const [dialogPreview, setDialogPreview] = useState<PreviewSource | null>(null);
  const [skills, setSkills] = useState<SkillInfo[]>([]);
  const [approvalQueue, setApprovalQueue] = useState<ApprovalAsk[]>([]);
  const approval = approvalQueue[0] ?? null;
  const [questionQueue, setQuestionQueue] = useState<QuestionAsk[]>([]);
  const question = questionQueue[0] ?? null;
  const [planReviewQueue, setPlanReviewQueue] = useState<PlanReviewAsk[]>([]);
  const planReview = planReviewQueue[0] ?? null;
  const approvalRoute = routeApproval(approval, taskView?.taskId ?? null);
  const surfaceApproval = approvalCardFor(approval, taskView?.taskId ?? null);
  const approvalPending = useMemo<ApprovalPending | null>(() => {
    if (!approvalRoute || approvalRoute.kind !== "pending") return null;
    const copy = approvalPendingCopy(approvalRoute, t, (taskId) => {
      const row = sidebarTasks.find((item) => item.taskId === taskId);
      return row
        ? taskRowTitle(row.taskId, row.task, row.title)
        : `#${taskId}`;
    });
    if (!copy) return null;
    const owner = pendingOpenTaskId(approvalRoute);
    return {
      ...copy,
      onOpen: owner == null ? closeTask : () => openTask(owner),
    };
  }, [approvalRoute, closeTask, openTask, sidebarTasks, t]);
  const [mode, setMode] = useState<PlanModeState>({ active: false, pending: false });
  const modeRequestRef = useRef<Promise<void> | null>(null);

  const transcriptRef = useRef<HTMLDivElement>(null);
  const messagesRef = useRef<HTMLDivElement>(null);
  const {
    viewportRef,
    headerRef,
    composerRef,
    showBack,
    followRef,
    scrollTo: scrollTranscriptTo,
    scheduleFollow: scheduleTranscriptFollow,
    handleScroll: handleFollowScroll,
    backToBottom,
    pinFollow,
    stickOnOpen,
    releaseFollow,
  } = useFollowScroll(transcriptRef, {
    contentRef: messagesRef,
    active: connectionReady && !taskView,
  });
  // Lazy history cursor: the next page seq plus its in-flight guard.
  const olderBeforeSeqRef = useRef<number | null>(null);
  const hasOlderRef = useRef(false);
  const [hasOlder, setHasOlder] = useState(false);
  const olderLoadingRef = useRef(false);
  const [loadingOlder, setLoadingOlder] = useState(false);
  // First extra page is fetched right after boot, not when the user nears the top.
  const olderWarmedRef = useRef(false);
  const olderAbortRef = useRef<AbortController | null>(null);
  const sidebarBeforeIdRef = useRef<number | null>(null);
  const sidebarHasMoreRef = useRef(false);
  const sidebarOlderLoadingRef = useRef(false);
  const sidebarAbortRef = useRef<AbortController | null>(null);
  const sidebarOlderAbortRef = useRef<AbortController | null>(null);
  const scrollAdjustRef = useRef<{ height: number; top: number } | null>(null);
  const handleEventRef = useRef<(event: ChatEvent) => void>(() => {});
  const composerMetaAbortRef = useRef<AbortController | null>(null);
  // Queue writes happen from transport callbacks too, so the ref is the
  // synchronous source of truth and state only drives rendering.
  const queueRef = useRef<QueuedMessage[]>([]);
  const commitQueue = useCallback((next: QueuedMessage[]) => {
    queueRef.current = next;
    setQueue(next);
  }, []);
  // Streaming text/thinking deltas land here and reach React at most once per
  // animation frame. Every non-delta event flushes first so ordering (and the
  // turn's final text) stays exact. Consecutive deltas of the same kind merge,
  // but a text/thinking switch keeps its order so process groups interleave.
  const pendingDeltasRef = useRef<Array<{ kind: "text" | "thinking"; delta: string }>>(
    [],
  );
  const frameRef = useRef<number | null>(null);
  const abortedRef = useRef(false);
  // A `done` carries run totals only as a fallback; once a usage `context`
  // note was folded, adding those totals again would double-bill the session.
  const runUsageSeenRef = useRef(false);
  const answeredApprovalRef = useRef<string | null>(null);
  const answeredQuestionRef = useRef<string | null>(null);
  // A busy "send now" message waits for the aborted run's `done` event so the
  // backend never treats it as a queued follow-up.
  const pendingImmediateRef = useRef<{
    text: string;
    files: File[];
    mentions: WorkspaceMention[];
    entry: UserEntry;
    plan: boolean;
  } | null>(null);

  const applyTranscriptSettings = useCallback((settings: SettingsView) => {
    setTranscriptView(normalizeTranscriptView(settings.transcriptView));
    setCollapseTiming(normalizeCollapseTiming(settings.collapseTiming));
    setFoldedReplies(normalizeFoldedReplies(settings.foldedReplies));
    setCodeBlockCollapsed(normalizeCodeBlockCollapsed(settings.codeBlockCollapsed));
    setPreviewMode(normalizePreviewMode(settings.previewMode));
  }, []);

  // A 401 on a remembered LAN node behaves like a wrong Wi-Fi password:
  // forget the stored key, disconnect, and reopen the LAN key dialog.
  const notifyLanUnauthorized = useCallback((active: NodeConnection | null): boolean => {
    if (active?.accountBound) {
      desktopSession.handleAccountNodeAuthFailure(401);
      return true;
    }
    if (!active || active.source !== "lan") return false;
    void forgetStoredLanNode(active.id).catch(() => {});
    setLanReauth({
      harnessId: active.id,
      name: active.label,
      origin: active.origin,
    });
    setConnectionsOpen(true);
    setConnectionError("Key 不正确，请重新输入");
    transport.disconnectNode("lan_unauthorized");
    return true;
  }, [desktopSession]);

  useEffect(() => {
    let previous = transport.getConnection();
    const unsubscribe = transport.subscribeConnection((next) => {
      if (!connectionIdentityEqual(previous, next)) {
        setConnectionError(null);
        setSseStatus("idle");
      }
      previous = next;
      setConnection(next);
    });
    return unsubscribe;
  }, []);

  useEffect(
    () => addGenerationListener((change) => setGeneration(change.generation)),
    [],
  );

  useEffect(() => {
    if (!desktop.isTauri) return;
    let disposed = false;
    let unlisten: (() => void) | null = null;
    void desktop
      .onAppProxyStatus((status) => {
        if (disposed) return;
        dispatchApps({
          type: "proxy-status",
          instanceId: status.instanceId,
          handle: status.handle,
          nodeId: status.nodeId,
          generation: status.generation,
          launchSeq: status.launchSeq,
          phase: status.phase,
          sessionId: status.sessionId ?? undefined,
          errorCode: status.errorCode ?? null,
          httpStatus: status.httpStatus ?? null,
        });
      })
      .then((stop) => {
        if (disposed) stop();
        else unlisten = stop;
      })
      .catch(() => {});
    return () => {
      disposed = true;
      unlisten?.();
    };
  }, []);

  useEffect(() => {
    const stopSidecar = initSidecarBridge();
    void desktopSession.init();
    return stopSidecar;
  }, [desktopSession]);

  useEffect(() => armSplashWatchdog(), []);

  useLayoutEffect(() => {
    if (!transport.isTauri) {
      dismissSplash();
      return;
    }
    const maybeDismiss = () => {
      if (
        desktopSession.getSnapshot().initialized ||
        connectionAllowsChat(transport.getConnection())
      ) {
        dismissSplash();
      }
    };
    maybeDismiss();
    const offSession = desktopSession.subscribe(maybeDismiss);
    const offConnection = transport.subscribeConnection(maybeDismiss);
    return () => {
      offSession();
      offConnection();
    };
  }, [desktopSession]);

  const applyHistoryPayload = useCallback(
    (history: Awaited<ReturnType<typeof transport.history>>) => {
      const converted = historyToEntries(history);
      setEntries(converted.entries);
      setSchedules(converted.schedules);
      setSessionStats(converted.stats);
      commitLiveStream(EMPTY_LIVE_STREAM);
      hasOlderRef.current = Boolean(history.hasMore && history.beforeSeq != null);
      olderBeforeSeqRef.current = history.beforeSeq ?? null;
      setHasOlder(hasOlderRef.current);
      runUsageSeenRef.current = false;
      pinFollow();
    },
    [commitLiveStream, pinFollow],
  );

  const handleHttpAuthFailure = useCallback(
    (status: number): boolean => {
      if (status === 401) return notifyLanUnauthorized(transport.getConnection());
      if (status === 403) return desktopSession.handleAccountNodeAuthFailure(403);
      return false;
    },
    [desktopSession, notifyLanUnauthorized],
  );

  const [controller] = useState(
    () =>
      new PageLoadController({
        transport,
        callbacks: {
          onHistory: applyHistoryPayload,
          onApps: (payload) => {
            dispatchApps({ type: "list", payload });
          },
          onMeta: (meta) => {
            if (meta.mode) setMode(meta.mode);
          },
          onHistoryState: setHistoryState,
          onAppsState: setAppsState,
          onSubscriptionError: setSubscriptionError,
          onSseStatus: (status) => {
            setSseStatus(status);
            if (status === "unauthorized") {
              if (!handleHttpAuthFailure(401)) {
                setConnectionError("节点凭据无效或已被撤销（401），请重新连接");
              }
            } else if (status === "forbidden") {
              if (!handleHttpAuthFailure(403)) {
                setConnectionError("节点凭据权限不足（403）");
              }
            } else if (status === "open") {
              setConnectionError(null);
            }
          },
          onHistoryFailure: (failure) => {
            if (!(failure instanceof HarnessError) || failure.status === null) {
              return;
            }
            if (!handleHttpAuthFailure(failure.status) && failure.status === 401) {
              setConnectionError(failure.message);
            }
          },
          onAppsFailure: (failure) => {
            if (failure instanceof HarnessError && failure.status !== null) {
              handleHttpAuthFailure(failure.status);
            }
          },
          onEvent: (event) => handleEventRef.current(event),
        },
      }),
  );

  const loadComposerMeta = useCallback(async () => {
    const current = transport.getConnection();
    if (!connectionAllowsChat(current)) return;
    const generation = transport.getConnectionGeneration();
    composerMetaAbortRef.current?.abort();
    const abort = new AbortController();
    composerMetaAbortRef.current = abort;
    const signal = abort.signal;
    const isCurrent = () =>
      !signal.aborted &&
      connectionAllowsChat(transport.getConnection()) &&
      transport.getConnectionGeneration() === generation;
    try {
      const [settingsResult, providersResult, metaResult] = await Promise.allSettled([
        transport.getSettings({ signal }),
        transport.providers({ signal }),
        controller.requestMeta(),
      ]);
      if (!isCurrent()) return;
      if (settingsResult.status === "fulfilled") {
        const settings = settingsResult.value;
        setBusySend(normalizeBusySend(settings.busySend));
        applyTranscriptSettings(settings);
        dispatchApps({ type: "settings", ratio: settings.appSplitRatio });
        // Chrome appearance lives in this window; apps read the node snapshot.
        persistHostAppearance({
          theme: detectTheme(),
          palette: detectPalette(),
          locale: detectLocale(),
          fontSize: detectChatFontSize(),
        });
        void autoStartVoiceModels();
      }
      if (metaResult.status === "fulfilled") {
        const meta = metaResult.value;
        setSkills(meta.skills ?? []);
        if (meta.mode) setMode(meta.mode);
      }
      if (providersResult.status === "fulfilled") {
        const loadedProviders = providersResult.value;
        // A catalog route may store no models of its own. If nothing is
        // selected yet, pick the first inherited id so the chat model is set.
        const active = loadedProviders.providers.find(
          (provider) => provider.id === loadedProviders.activeProvider,
        );
        const first = active ? resolveProviderModels(active)[0] : undefined;
        if (active && !loadedProviders.activeModel && first) {
          try {
            await transport.selectModel(active.id, first.id);
          } catch {
            // The inherited list still shows; the user can pick a model in Settings.
          }
        }
      }
    } finally {
      if (composerMetaAbortRef.current === abort) composerMetaAbortRef.current = null;
    }
  }, [applyTranscriptSettings, controller]);

  const reloadApps = useCallback(() => {
    setAppsActionError(null);
    return controller.reloadApps();
  }, [controller]);

  const appsLoading = appsState.loading;
  const appsError =
    appsActionError ??
    (appsState.error
      ? t(appsState.loaded ? "apps.refreshFailed" : "apps.loadFailed", {
          message: appsState.error,
        })
      : null);
  const historyError = historyState.error
    ? t(historyState.loaded ? "history.refreshFailed" : "history.loadFailed", {
        message: historyState.error,
      })
    : null;

  const appTasks = useMemo(() => {
    const ids = new Set<number>(devTaskIds(appPlatform.apps));
    for (const entry of entries) {
      if (entry.kind !== "assistant") continue;
      for (const card of entry.taskCards) ids.add(card.taskId);
      for (const report of entry.taskReports) ids.add(report.taskId);
    }
    return Array.from(ids).sort((left, right) => right - left);
  }, [entries, appPlatform.apps]);

  const releaseAppProxy = useCallback(
    (
      binding: AppProxyBinding | null | undefined,
      instanceId: string,
    ): void => {
      if (!binding || !transport.isTauri) return;
      void desktop
        .appProxyRelease({
          handle: binding.handle,
          nodeId: binding.nodeId,
          generation: binding.generation,
          instanceId,
          launchSeq: binding.launchSeq,
        })
        .catch(() => {});
    },
    [],
  );

  const createAppProxyForRecord = useCallback(
    async (
      record: AppOpenRecord,
      instanceId: string,
      generation: number,
    ): Promise<AppProxyBinding | null> => {
      const connection = transport.getConnection();
      if (
        !shouldUseDesktopAppProxy(transport.isTauri, connection) ||
        !connection ||
        !record.launch_ticket ||
        !record.launch_url
      ) {
        return null;
      }
      const launchSeq = ++appLaunchSeqRef.current;
      const info = await desktop.appProxyCreate({
        nodeId: connection.id,
        generation,
        instanceId,
        launchSeq,
        appKey: record.app.key,
        nodeBase: connection.origin,
        uiType: record.app.uiType,
      });
      if (
        transport.getConnectionGeneration() !== generation ||
        transport.getConnection()?.id !== connection.id ||
        closedAppTabsRef.current.has(instanceId)
      ) {
        void desktop
          .appProxyRelease({
            handle: info.handle,
            nodeId: connection.id,
            generation,
            instanceId,
            launchSeq,
          })
          .catch(() => {});
        return null;
      }
      let origin = "";
      try {
        const parsed = new URL(info.launchUrl);
        if (
          parsed.protocol !== "http:" ||
          parsed.hostname !== "127.0.0.1" ||
          !parsed.port
        ) {
          throw new Error("invalid proxy origin");
        }
        origin = parsed.origin;
      } catch {
        void desktop
          .appProxyRelease({
            handle: info.handle,
            nodeId: connection.id,
            generation,
            instanceId,
            launchSeq,
          })
          .catch(() => {});
        return null;
      }
      return {
        handle: info.handle,
        launchUrl: info.launchUrl,
        origin,
        nodeId: connection.id,
        generation,
        launchSeq,
        sessionId: null,
        phase: "establishing",
        errorCode: null,
      };
    },
    [],
  );

  const attachAppProxy = useCallback(
    async (
      record: AppOpenRecord,
      instanceId: string,
      generation: number,
    ): Promise<void> => {
      try {
        const proxy = await createAppProxyForRecord(
          record,
          instanceId,
          generation,
        );
        if (!proxy) return;
        if (
          closedAppTabsRef.current.has(instanceId) ||
          !appPlatformRef.current.open.some(
            (tab) => tab.instanceId === instanceId,
          )
        ) {
          releaseAppProxy(proxy, instanceId);
          return;
        }
        dispatchApps({ type: "proxy", instanceId, proxy });
      } catch (failure) {
        if (
          closedAppTabsRef.current.has(instanceId) ||
          !appPlatformRef.current.open.some(
            (tab) => tab.instanceId === instanceId,
          )
        ) {
          return;
        }
        dispatchApps({
          type: "open-failed",
          instanceId,
          message: t("apps.openFailed", {
            message: `${t(appProxyErrorReasonKey("launch_failed"))} ${appErrorMessage(failure)}`.trim(),
          }),
        });
      }
    },
    [createAppProxyForRecord, releaseAppProxy, t],
  );

  const requestAppTicket = useCallback(
    (options: {
      appKey: string;
      instanceId: string;
      existing: boolean;
    }): Promise<void> => {
      const now = Date.now();
      pendingAppOpensRef.current = prunePendingAppOpens(
        pendingAppOpensRef.current,
        now,
      );
      const inFlight = pendingAppOpenForRpc(
        pendingAppOpensRef.current,
        options.instanceId,
      );
      if (inFlight?.promise) return inFlight.promise;
      const generation = transport.getConnectionGeneration();
      pendingAppOpensRef.current = beginPendingAppOpen(
        pendingAppOpensRef.current,
        options.appKey,
        options.instanceId,
        generation,
        now,
      );
      const entry =
        pendingAppOpensRef.current[pendingAppOpensRef.current.length - 1];
      if (options.existing) {
        dispatchApps({ type: "opening", instanceId: options.instanceId });
      }
      const run = (async () => {
        try {
          const raw = await transport.appsOpen(options.appKey);
          const record = resolveAppRecord(raw);
          const outcome = settlePendingAppOpenRpc(
            pendingAppOpensRef.current,
            options.instanceId,
            generation,
            true,
            transport.getConnectionGeneration(),
          );
          pendingAppOpensRef.current = outcome.entries;
          if (!outcome.accepted) return;
          dispatchApps({
            type: "opened",
            record,
            instanceId: options.instanceId,
            replaceTicket: true,
          });
          if (
            shouldUseDesktopAppProxy(
              transport.isTauri,
              transport.getConnection(),
            )
          ) {
            await attachAppProxy(record, options.instanceId, generation);
          }
        } catch (failure) {
          const outcome = settlePendingAppOpenRpc(
            pendingAppOpensRef.current,
            options.instanceId,
            generation,
            false,
            transport.getConnectionGeneration(),
          );
          pendingAppOpensRef.current = outcome.entries;
          // Closed tab / old node: discard the stale failure silently.
          if (!outcome.accepted) return;
          // Existing tabs (retry / refresh) already occupy the pane, so report
          // the failure even when the matching SSE has not arrived yet.
          if (options.existing || outcome.entry?.sseSettled) {
            dispatchApps({
              type: "open-failed",
              instanceId: options.instanceId,
              message: t("apps.openFailed", {
                message: appErrorMessage(failure),
              }),
            });
          }
          throw failure;
        }
      })();
      if (entry) entry.promise = run;
      return run;
    },
    [attachAppProxy, t],
  );

  const openApp = useCallback(
    async (key: string) => {
      setLaunchpadOpen(false);
      setAppsActionError(null);
      setAppPaneVisible(true);
      dispatchPreview({ type: "select", id: null });
      const current = appPlatformRef.current;
      const target = planAppOpen({
        key,
        apps: current.apps,
        open: current.open,
        pending: pendingAppOpensRef.current,
        newInstanceId: createAppInstanceId(),
      });
      if (target.mode === "coalesce") {
        pendingAppOpensRef.current = prunePendingAppOpens(
          pendingAppOpensRef.current,
        );
        const pending = pendingAppOpensRef.current.find(
          (entry) =>
            entry.instanceId === target.instanceId &&
            !entry.cancelled &&
            !entry.rpcSettled,
        );
        if (pending?.promise) await pending.promise;
        return;
      }
      if (target.mode === "select") {
        dispatchApps({ type: "select", key: target.instanceId });
        return;
      }
      await requestAppTicket({
        appKey: key,
        instanceId: target.instanceId,
        existing: target.existing,
      });
    },
    [requestAppTicket],
  );

  useEffect(() => {
    setOpenAppHandler(openApp);
    return () => setOpenAppHandler(null);
  }, [openApp]);

  const handleOpenKnowledgeImport = useCallback(
    (artifactId: string) => {
      appNavigationNonceRef.current += 1;
      setKnowledgeImportRequest({
        artifactId,
        nonce: appNavigationNonceRef.current,
      });
      void openApp("release:knowledge").catch((failure) => {
        setAppsActionError(
          t("apps.openFailed", { message: appErrorMessage(failure) }),
        );
      });
    },
    [openApp, t],
  );

  const handleOpenLibraryTask = useCallback(
    (taskId: number) => {
      appNavigationNonceRef.current += 1;
      setLibraryTaskRequest({ taskId, nonce: appNavigationNonceRef.current });
      void openApp("release:library").catch((failure) => {
        setAppsActionError(
          t("apps.openFailed", { message: appErrorMessage(failure) }),
        );
      });
    },
    [openApp, t],
  );

  const launchApp = useCallback(
    async (key: string) => {
      setLaunchpadOpen(false);
      setAppsActionError(null);
      setAppPaneVisible(true);
      try {
        await openApp(key);
      } catch (failure) {
        setAppsActionError(
          t("apps.openFailed", { message: appErrorMessage(failure) }),
        );
        setLaunchpadOpen(true);
      }
    },
    [openApp, t],
  );

  const closeAppTab = useCallback(
    (instanceId: string) => {
      const record = appPlatformRef.current.open.find(
        (entry) => entry.instanceId === instanceId,
      );
      closedAppTabsRef.current.add(instanceId);
      pendingAppOpensRef.current = cancelPendingAppOpens(
        pendingAppOpensRef.current,
        instanceId,
      );
      releaseAppProxy(record?.proxy, instanceId);
      dispatchApps({ type: "closed", key: instanceId });
      const remainingApps = appPlatformRef.current.open.filter(
        (entry) => entry.instanceId !== instanceId,
      );
      if (
        remainingApps.length === 0 &&
        previewPaneRef.current.selectedId === null &&
        previewPaneRef.current.tabs.length > 0
      ) {
        const lastPreview =
          previewPaneRef.current.tabs[previewPaneRef.current.tabs.length - 1];
        if (lastPreview) dispatchPreview({ type: "select", id: lastPreview.id });
      }
      if (!record) return;
      const key = record.app.key;
      const sessionId = record.proxy?.sessionId?.trim();
      if (sessionId) {
        void transport.appsClose(key, sessionId).catch(() => {});
        return;
      }
      const remoteProxy = shouldUseDesktopAppProxy(
        transport.isTauri,
        transport.getConnection(),
      );
      const remaining = appPlatformRef.current.open.filter(
        (entry) => entry.instanceId !== instanceId && entry.app.key === key,
      ).length;
      const pendingSameApp = pendingAppOpensRef.current.some(
        (entry) => entry.appKey === key && !entry.cancelled,
      );
      // Old nodes do not return a session_id. Release the local instance
      // immediately above; only send the legacy app-wide close for the last
      // same-app instance with no pending open request.
      if (!remoteProxy || (remaining === 0 && !pendingSameApp)) {
        void transport.appsClose(key).catch(() => {});
      }
    },
    [releaseAppProxy],
  );

  const openPreview = useCallback((source: PreviewSource) => {
    if (transport.isTauri && previewMode === "tab") {
      dispatchPreview({ type: "open", source });
      setAppPaneVisible(true);
      setDialogPreview(null);
      return;
    }
    setDialogPreview(source);
  }, [previewMode]);

  useEffect(() => {
    if (transport.isTauri && previewMode === "tab") {
      setDialogPreview(null);
      return;
    }
    dispatchPreview({ type: "clear" });
  }, [previewMode]);

  const closePreviewTab = useCallback((id: string) => {
    const appIds = appPlatformRef.current.open.map((entry) => entry.instanceId);
    const previewIds = previewPaneRef.current.tabs.map((tab) => tab.id);
    const fallback = adjacentPaneTabId(appIds, previewIds, id);
    dispatchPreview({
      type: "close",
      id,
      fallbackPreviewId:
        fallback && isPreviewTabId(fallback) ? fallback : null,
    });
    if (fallback && !isPreviewTabId(fallback)) {
      dispatchApps({ type: "select", key: fallback });
    }
  }, []);

  const selectPaneTab = useCallback((key: string) => {
    if (isPreviewTabId(key)) {
      dispatchPreview({ type: "select", id: key });
      return;
    }
    dispatchPreview({ type: "select", id: null });
    dispatchApps({ type: "select", key });
  }, []);

  const refreshApp = useCallback(
    async (instanceId: string) => {
      const record = appPlatformRef.current.open.find(
        (entry) => entry.instanceId === instanceId,
      );
      if (!record) return;
      await requestAppTicket({
        appKey: record.app.key,
        instanceId,
        existing: true,
      });
    },
    [requestAppTicket],
  );

  const changeAppSplitRatio = useCallback((ratio: number) => {
    dispatchApps({ type: "ratio", ratio });
  }, []);

  const commitAppSplitRatio = useCallback((ratio: number) => {
    dispatchApps({ type: "ratio", ratio });
    void transport.saveAppearance({ appSplitRatio: ratio }).catch(() => {});
  }, []);

  const settingsWasOpen = useRef(false);
  useEffect(() => {
    if (settingsOpen) {
      settingsWasOpen.current = true;
      return;
    }
    if (settingsWasOpen.current) {
      settingsWasOpen.current = false;
      if (connectionReady) void loadComposerMeta();
    }
  }, [settingsOpen, loadComposerMeta, connectionReady]);

  const flushDeltas = useCallback(() => {
    if (frameRef.current !== null) {
      window.cancelAnimationFrame(frameRef.current);
      frameRef.current = null;
    }
    const pending = pendingDeltasRef.current;
    if (pending.length === 0) return;
    pendingDeltasRef.current = [];
    let meter = liveStreamRef.current.meter;
    const stamped = Date.now();
    setEntries((previous) =>
      withLiveAssistant(
        previous,
        (assistant) => {
          let next = assistant;
          for (const chunk of pending) {
            meter = pushLiveDelta(meter, chunk.delta, stamped);
            next =
              chunk.kind === "text"
                ? appendText(finishThinking(next), chunk.delta)
                : appendThinking(next, chunk.delta);
          }
          return next;
        },
        false,
      ),
    );
    if (meter !== liveStreamRef.current.meter) {
      commitLiveStream({ ...liveStreamRef.current, meter });
    }
    scheduleTranscriptFollow();
  }, [commitLiveStream, scheduleTranscriptFollow]);

  const scheduleFlush = useCallback(() => {
    if (frameRef.current !== null) return;
    frameRef.current = window.requestAnimationFrame(() => {
      frameRef.current = null;
      flushDeltas();
    });
  }, [flushDeltas]);

  /**
   * Paint one outgoing user message and hand it to the backend. An immediate
   * run opens a fresh assistant row after the user entry.
   */
  const launch = useCallback(
    (
      text: string,
      picked: File[],
      options: {
        entry?: UserEntry;
        now?: boolean;
        keepDraft?: boolean;
        mentions?: WorkspaceMention[];
        plan?: boolean;
      } = {},
    ) => {
      controller.noteTranscriptMutation();
      const refs = options.mentions ?? [];
      const plan = options.plan ?? options.entry?.plan ?? false;
      const entry: UserEntry = options.entry ?? userEntry(text, picked, { plan });
      // Paint the turn immediately so a send failure has a row to land on. An
      // immediate send already painted the user row while aborting; reuse it by
      // id instead of appending a duplicate bubble.
      setEntries((previous) => {
        const settled = dropEmptyLiveAssistants(
          settleLiveAssistants(previous, "interrupted"),
        );
        return settled.some((item) => item.id === entry.id)
          ? [...settled, newAssistant()]
          : [...settled, entry, newAssistant()];
      });
      if (!options.entry && !options.keepDraft) {
        setDraft("");
        setFiles([]);
        setMentions([]);
        setQuotes([]);
        pinFollow();
        scheduleTranscriptFollow();
      }
      abortedRef.current = false;
      setRunning(true);
      setNow(Date.now());
      transport.send(text, picked, refs, options.now, plan).catch((error) => {
        if (!options.keepDraft) {
          setFiles((current) => (current.length ? current : picked));
        }
        const message = (error as Error).message || String(error);
        setRunning(false);
        setEntries((previous) =>
          withLiveAssistant(previous, (assistant) =>
            settleAssistant({ ...assistant, error: message }, "error"),
          ),
        );
      });
    },
    [pinFollow, scheduleTranscriptFollow],
  );

  /**
   * Interrupt the live run and start a fresh turn with one message. The row is
   * painted immediately; the send is held until the aborted run reports `done`
   * so the backend never treats it as a queued follow-up.
   */
  const beginImmediate = useCallback(
    (
      text: string,
      picked: File[],
      entry: UserEntry,
      refs: WorkspaceMention[],
      plan = false,
    ) => {
      // Commit every delta already received before the new row is inserted, so
      // the interrupted reply keeps everything it has shown instead of losing
      // the last buffered frame to the abort.
      controller.noteTranscriptMutation();
      flushDeltas();
      setEntries((previous) => [...previous, entry]);
      pendingImmediateRef.current = { text, files: picked, mentions: refs, entry, plan };
      abortedRef.current = true;
      setApprovalQueue([]);
      setQuestionQueue([]);
      void transport.abort().catch(() => {
        // The run may already be idle; fall back to sending immediately so the
        // message is not stranded.
        const pending = pendingImmediateRef.current;
        if (!pending) return;
        pendingImmediateRef.current = null;
        setEntries((previous) => withLiveAssistant(previous, closeLiveTurn, false));
        launch(pending.text, pending.files, {
          entry: pending.entry,
          now: true,
          mentions: pending.mentions,
          plan: pending.plan,
        });
      });
    },
    [flushDeltas, launch],
  );

  /** Send the next queued message as its own turn once the live run settles. */
  const flushQueued = useCallback(() => {
    const [next, ...rest] = queueRef.current;
    if (!next) return;
    commitQueue(rest);
    launch(next.text, next.files, {
      entry: userEntry(next.text, next.files, {
        id: next.id,
        timestamp: next.createdAt,
        plan: next.plan,
      }),
      keepDraft: true,
      now: true,
      mentions: next.mentions,
      plan: next.plan,
    });
  }, [commitQueue, launch]);

  /**
   * Interject every queued message into the live run. The rows move into the
   * transcript under the current reply, and the agent injects them before its
   * next model call instead of waiting for the run to stop.
   */
  const interjectQueue = useCallback(() => {
    if (!running || queueRef.current.length === 0) return;
    const pending = queueRef.current;
    commitQueue([]);
    // Paint the rows first so a turn-start that races the injection still
    // opens its assistant below them.
    controller.noteTranscriptMutation();
    setEntries((previous) => [
      ...settleLiveAssistants(previous, "interrupted"),
      ...pending.map((message) =>
        userEntry(message.text, message.files, {
          id: message.id,
          timestamp: message.createdAt,
          plan: message.plan,
        }),
      ),
    ]);
    pinFollow();
    scheduleTranscriptFollow();
    void (async () => {
      const failed: QueuedMessage[] = [];
      for (const message of pending) {
        try {
          await transport.steer(
            message.text,
            message.files,
            message.mentions,
            message.plan,
          );
        } catch {
          failed.push(message);
        }
      }
      if (failed.length > 0) {
        const failedIds = new Set(failed.map((message) => message.id));
        setEntries((previous) =>
          previous.filter((entry) => !failedIds.has(entry.id)),
        );
        commitQueue([...failed, ...queueRef.current]);
      }
    })();
  }, [commitQueue, pinFollow, running, scheduleTranscriptFollow]);

  const compactionJobError = useCallback(
    (job: CompactionJobView): string | undefined => compactJobErrorMessage(t, job),
    [t],
  );

  const handleEvent = useCallback(
    (event: ChatEvent) => {
      if (event.type === "tts-play") {
        void playTtsClip(event.id, `clip:${event.id}`, event.duration_ms);
        return;
      }
      if (event.type === "composer-draft") {
        const text = event.text.trim();
        if (text) {
          setDraft(text);
          setFocusSignal((value) => value + 1);
        }
        return;
      }
      controller.noteTranscriptMutation();
      if (event.type === "text-delta") {
        const pending = pendingDeltasRef.current;
        const last = pending[pending.length - 1];
        if (last?.kind === "text") last.delta += event.delta;
        else pending.push({ kind: "text", delta: event.delta });
        scheduleFlush();
        return;
      }
      if (event.type === "thinking-delta") {
        const pending = pendingDeltasRef.current;
        const last = pending[pending.length - 1];
        if (last?.kind === "thinking") last.delta += event.delta;
        else pending.push({ kind: "thinking", delta: event.delta });
        scheduleFlush();
        return;
      }
      // Tool/error/settlement events are ordering-sensitive: everything the
      // stream buffered belongs before them.
      flushDeltas();

      switch (event.type) {
        case "user":
          setEntries((previous) => applyUserEvent(previous, event));
          break;

        case "live-snapshot": {
          setRunning(Boolean(event.busy));
          if (event.busy) {
            setNow(Date.now());
            const approvals: ApprovalAsk[] = (event.approvals ?? []).map((item) => ({
              requestId: item.request_id,
              toolName: item.tool_name,
              permissions: item.permissions,
              justification: item.justification,
              command: item.command ?? undefined,
              rememberable: Boolean(item.rememberable),
              taskId: item.taskId ?? undefined,
            }));
            const questions: QuestionAsk[] = (event.questions ?? []).map((item) => ({
              requestId: item.request_id,
              questions: (item.questions ?? []).map((question, index) => ({
                id: question.id?.trim() || `q${index + 1}`,
                question: question.question,
                header: question.header ?? "",
                options: question.options ?? [],
                multi_select: Boolean(question.multi_select),
              })),
            }));
            const reviews: PlanReviewAsk[] = (event.plan_reviews ?? [])
              .filter((item) => item.taskId == null && item.subAgentId == null)
              .map((item) => ({
                requestId: item.request_id,
                plan: item.plan,
                title: item.title,
                path: item.path ?? undefined,
              }));
            answeredApprovalRef.current = null;
            answeredQuestionRef.current = null;
            setApprovalQueue(approvals);
            setQuestionQueue(questions);
            setPlanReviewQueue(reviews);
            setEntries((previous) => {
              let next = applyLiveSnapshot(previous, event);
              for (const ask of questions) {
                next = withLiveAssistant(
                  next,
                  (assistant) => bindQuestionAsk(assistant, ask),
                  false,
                );
              }
              return next;
            });
          } else {
            setApprovalQueue([]);
            setQuestionQueue([]);
            setPlanReviewQueue([]);
          }
          for (const job of event.compaction_jobs ?? []) {
            setEntries((previous) =>
              applyCompactJob(
                previous,
                job,
                compactionJobError(job),
                liveAssistantIndex(previous),
              ),
            );
          }
          break;
        }

        case "turn-start":
          commitLiveStream(settleLiveMeter(liveStreamRef.current));
          setRunning(true);
          setNow(Date.now());
          setApprovalQueue([]);
          setQuestionQueue([]);
          abortedRef.current = false;
          runUsageSeenRef.current = false;
          setSessionStats((stats) => foldSessionStats(stats, event));
          setEntries((previous) => {
            // An interjected message sits below the still-live row. Settle that
            // row and open a fresh assistant under the new messages instead of
            // growing the old reply across them.
            const liveIndex = liveAssistantIndex(previous);
            const userAfter =
              liveIndex !== -1 &&
              previous
                .slice(liveIndex + 1)
                .some((entry) => entry.kind === "user");
            if (!userAfter) {
              return absorbTrailingReportOnly(previous, (assistant) =>
                startTurn(assistant),
              );
            }
            const next = [...previous];
            const live = next[liveIndex] as AssistantEntry;
            // Never drop the interrupted row: even when it has no blocks yet,
            // keeping it makes the interruption explicit instead of silently
            // swallowing whatever the previous turn had already produced.
            next[liveIndex] = settleAssistant(
              live,
              live.error ? "error" : "stop",
            );
            return [...next, startTurn(newAssistant())];
          });
          break;

        case "step-start":
          commitLiveStream(settleLiveMeter(liveStreamRef.current));
          setSessionStats((stats) => foldSessionStats(stats, event));
          break;

        case "compaction-start":
          setEntries((previous) => {
            if (previous.some((entry) => entry.kind === "compact" && entry.live)) {
              return previous;
            }
            const compact = {
              kind: "compact" as const,
              id: uid("compact"),
              timestamp: Date.now(),
              count: 0,
              summary: "",
              live: true,
            };
            // Sit the fold in front of the live reply so the upcoming text
            // stays in that row instead of spawning an empty bubble.
            const liveIndex = liveAssistantIndex(previous);
            if (liveIndex === -1) return [...previous, compact];
            const next = [...previous];
            next.splice(liveIndex, 0, compact);
            return next;
          });
          break;

        case "compaction-end":
          setEntries((previous) => {
            const next = [...previous];
            for (let index = next.length - 1; index >= 0; index -= 1) {
              const entry = next[index];
              if (entry.kind !== "compact" || !entry.live) continue;
              if (event.shadowed <= 0 && !event.summary) {
                next.splice(index, 1);
              } else {
                next[index] = {
                  ...entry,
                  live: false,
                  count: event.shadowed,
                  summary: event.summary,
                };
              }
              break;
            }
            return next;
          });
          break;

        case "compaction-job": {
          const job = event.job;
          setEntries((previous) =>
            applyCompactJob(
              previous,
              job,
              compactionJobError(job),
              liveAssistantIndex(previous),
            ),
          );
          break;
        }

        case "thinking-start":
          setEntries((previous) =>
            withLiveAssistant(
              previous,
              (assistant) => startThinking(assistant),
              false,
            ),
          );
          break;

        case "thinking-end":
          setEntries((previous) =>
            withLiveAssistant(
              previous,
              (assistant) => finishThinking(assistant),
              false,
            ),
          );
          break;

        case "context-inject":
          setEntries((previous) =>
            withLiveAssistant(
              previous,
              (assistant) =>
                pushInject(assistant, {
                  kind: "inject",
                  id: uid("inject"),
                  producer: event.producer,
                  label: event.label,
                  form: event.form,
                  text: event.text,
                }),
              false,
            ),
          );
          break;

        case "approval-ask":
          answeredApprovalRef.current = null;
          setApprovalQueue((queue) => [
            ...queue,
            {
              requestId: event.request_id,
              toolName: event.tool_name,
              permissions: event.permissions,
              justification: event.justification,
              command: event.command ?? undefined,
              rememberable: Boolean(event.rememberable),
              taskId: event.taskId ?? undefined,
            },
          ]);
          break;

        case "approval-dismiss":
          setApprovalQueue((queue) => dismissApproval(queue, event.request_id));
          break;

        case "mode":
          setMode({ active: event.active, pending: event.pending });
          break;

        case "todo":
          setEntries((previous) =>
            withLatestAssistant(previous, (assistant) =>
              applyTodo(assistant, event.todos),
            ),
          );
          break;

        case "subagent": {
          const agent = event.agent;
          const taskId = typeof agent.taskId === "number" ? agent.taskId : undefined;
          if (
            agent.event === "question-answered" ||
            agent.event === "question-unanswered"
          ) {
            // A relayed worker question answered from the task popup settles
            // the lead composer card on this client as well.
            setQuestionQueue([]);
          }
          if (taskId !== undefined) {
            const status =
              typeof agent.status === "string" ? agent.status : undefined;
            const waiting = agent.event === "waiting-user";
            const capability =
              agent.capability === "cua" || agent.capability === "browser"
                ? agent.capability
                : undefined;
            const capabilityApp =
              typeof agent.capabilityApp === "string"
                ? agent.capabilityApp
                : undefined;
            const patch: Partial<TaskCard> = {
              ...(waiting
                ? { status: "waiting_user" }
                : status
                  ? { status }
                  : {}),
            };
            if (capability) {
              patch.capability = capability;
              patch.capabilityActive = agent.capabilityActive === true;
              if (capabilityApp) patch.capabilityApp = capabilityApp;
            }
            setEntries((previous) =>
              updateTaskCardEntry(previous, taskId, patch),
            );
            const kind = typeof agent.event === "string" ? agent.event : "";
            setSidebarTasks((previous) =>
              applyTaskListEvent(previous, taskId, kind, patch),
            );
            draftTasks.event(taskId, kind, status);
          }
          setEntries((previous) =>
            updateSubagentEntry(previous, agent, applySubagent),
          );
          break;
        }

        case "subagent-settled": {
          const agent = event.agent;
          const taskId = typeof agent.taskId === "number" ? agent.taskId : undefined;
          if (taskId !== undefined) {
            const reason =
              typeof agent.stopReason === "string" ? agent.stopReason : "";
            const status =
              reason === "completed"
                ? "completed"
                : reason === "interrupted"
                  ? "interrupted"
                  : reason
                    ? "failed"
                    : "sleeping";
            setEntries((previous) =>
              updateTaskCardEntry(previous, taskId, { status }),
            );
            setSidebarTasks((previous) =>
              patchTaskCard(previous, taskId, { status }),
            );
            draftTasks.refresh(taskId);
          }
          setEntries((previous) =>
            updateSubagentEntry(previous, agent, settleSubagent),
          );
          break;
        }

        case "subagent-summary": {
          // The report and artifacts belong to the overlay only. The lead
          // transcript changes nothing except the task card status.
          const taskId =
            typeof event.agent.taskId === "number" ? event.agent.taskId : undefined;
          if (taskId !== undefined) {
            setEntries((previous) =>
              updateTaskCardEntry(previous, taskId, { status: "completed" }),
            );
            setSidebarTasks((previous) =>
              patchTaskCard(previous, taskId, { status: "completed" }),
            );
            draftTasks.refresh(taskId);
          }
          break;
        }

        case "subagent-report": {
          const files = presentedFromDetails({ files: event.files });
          const report = event.task_report;
          const changes = workspaceChangesFromRecord(event.workspace_changes);
          const status =
            report?.status === "failed"
              ? "failed"
              : report?.status === "interrupted"
                ? "interrupted"
                : "completed";
          setEntries((previous) =>
            applyTaskReportEvent(previous, {
              taskId: event.task_id,
              status,
              report,
              files,
              changes,
              summary: event.summary,
            }),
          );
          setSidebarTasks((previous) =>
            patchTaskCard(previous, event.task_id, { status }),
          );
          draftTasks.refresh(event.task_id);
          break;
        }

        case "plan-review-ask":
          // Worker plans belong to their task popup; the lead composer only
          // shows its own plan-review card.
          if (event.taskId != null || event.subAgentId != null) break;
          setPlanReviewQueue((queue) => [
            ...queue,
            {
              requestId: event.request_id,
              plan: event.plan,
              title: event.title,
              path: event.path,
            },
          ]);
          break;

        case "question-ask": {
          const ask: QuestionAsk = {
            requestId: event.request_id,
            questions: event.questions.map((item, itemIndex) => ({
              id: item.id?.trim() || `q${itemIndex + 1}`,
              question: item.question,
              header: item.header ?? "",
              options: item.options ?? [],
              multi_select: Boolean(item.multi_select),
            })),
          };
          answeredQuestionRef.current = null;
          setQuestionQueue((queue) => [...queue, ask]);
          // Bind the running process row so the settled Q&A lands there
          // after the composer overlay is answered.
          setEntries((previous) =>
            withLiveAssistant(
              previous,
              (assistant) => bindQuestionAsk(assistant, ask),
              false,
            ),
          );
          break;
        }

        case "tool-start":
          setEntries((previous) =>
            withLiveAssistant(
              previous,
              (assistant) =>
                startTool(finishThinking(assistant), {
                  kind: "tool",
                  id: event.tool_call_id,
                  name: event.tool_name,
                  args: event.args || {},
                  content: "",
                  isError: false,
                  running: true,
                  details: null,
                }),
              false,
            ),
          );
          break;

        case "tool-update":
          setEntries((previous) =>
            withLiveAssistant(
              previous,
              (assistant) =>
                updateTool(assistant, event.tool_call_id, (step) => ({
                  ...step,
                  content: event.text || step.content,
                  args: event.args || step.args,
                })),
              false,
            ),
          );
          break;

        case "tool-end": {
          const schedule = scheduleFromDetails(event.details, event.tool_name);
          const planCard = planCardFromDetails(event.details, event.tool_call_id);
          const presented =
            event.tool_name === "present"
              ? presentedFromDetails(event.details)
              : [];
          const citations = citationsFromDetails(event.details);
          const taskCards = taskCardsFromDetails(event.details);
          setEntries((previous) =>
            withLiveAssistant(
              previous,
              (assistant) => {
                const next = updateTool(assistant, event.tool_call_id, (step) => ({
                  ...step,
                  content: event.content || step.content,
                  isError: Boolean(event.is_error),
                  running: false,
                  details: event.details || step.details,
                  ask: undefined,
                }));
                const withSchedule = schedule ? addCard(next, schedule) : next;
                const withPlan = planCard ? addPlanCard(withSchedule, planCard) : withSchedule;
                const withTasks = taskCards.reduce(addTaskCard, withPlan);
                const withFiles =
                  presented.length > 0
                    ? addPresentedFiles(withTasks, presented)
                    : withTasks;
                if (citations.length === 0) return withFiles;
                const merged = mergeCitations(withFiles.citations, citations);
                return merged === withFiles.citations
                  ? withFiles
                  : { ...withFiles, citations: merged };
              },
              false,
            ),
          );
          if (taskCards.length > 0) {
            setSidebarTasks((previous) => mergeTaskCards(previous, taskCards));
          }
          break;
        }

        case "job":
          setEntries((previous) => {
            // A job notice is an injected user-role message in the log, so the
            // backend wakes the model with it. In the UI it stays inside the
            // current process group as a settled tool row instead of splitting
            // the turn into a separate card.
            const step = jobToolStep(event.job);
            return liveAssistantIndex(previous) !== -1
              ? withLiveAssistant(
                  previous,
                  (assistant) => startTool(finishThinking(assistant), step),
                  false,
                )
              : withLatestAssistant(previous, (assistant) =>
                  startTool(finishThinking(assistant), step),
                );
          });
          break;

        case "schedule-created":
          setSchedules((previous) => mergeSchedule(previous, event.schedule));
          setEntries((previous) =>
            withLiveAssistant(previous, (assistant) => addCard(assistant, event.schedule), false),
          );
          break;

        case "schedule-trigger":
          setSchedules((previous) => mergeSchedule(previous, event.schedule));
          setEntries((previous) => {
            const closed = withLiveAssistant(
              previous,
              (assistant) => {
                if (!assistantText(assistant).trim() && assistantSteps(assistant).length === 0) {
                  return assistant;
                }
                return settleAssistant(
                  assistant,
                  assistant.error ? "error" : "stop",
                );
              },
              false,
            );
            return [
              ...closed,
              {
                kind: "reminder",
                id: uid("reminder"),
                schedule: event.schedule,
                occurrenceAt: event.occurrence_at,
                prompt: event.schedule.prompt,
              },
            ];
          });
          break;

        case "error":
          setEntries((previous) =>
            withLatestAssistant(previous, (assistant) => ({
              ...assistant,
              error: event.log_path
                ? `${event.message}\n${event.log_path}`
                : event.message,
            })),
          );
          break;

        case "done":
          commitLiveStream(settleLiveMeter(liveStreamRef.current));
          setSessionStats((stats) =>
            foldDoneStats(stats, event, runUsageSeenRef.current),
          );
          setEntries((previous) => {
            const dropped = dropEmptyLiveAssistants(previous);
            const settleDone = (assistant: AssistantEntry) => {
              const produced =
                assistantText(assistant).trim().length > 0 ||
                assistantSteps(assistant).some((step) => step.kind === "tool");
              const aborted =
                abortedRef.current ||
                assistant.stopReason === "aborted" ||
                Boolean(assistant.error && /abort/i.test(assistant.error));
              const stopReason =
                assistant.stopReason === "aborted" ||
                assistant.stopReason === "interrupted"
                  ? assistant.stopReason
                  : aborted
                    ? "aborted"
                    : produced || !assistant.error
                      ? "stop"
                      : "error";
              // A backend that puts usage on `done` still gets a metrics row
              // when the per-call `context` note was skipped.
              return applyDoneUsage(
                settleAssistant(assistant, stopReason, event.duration_ms),
                event,
              );
            };
            const live = liveAssistantIndex(dropped);
            if (live !== -1) {
              return withLiveAssistant(dropped, settleDone, false);
            }
            return withLatestAssistant(dropped, settleDone);
          });
          setRunning(false);
          setFocusSignal((value) => value + 1);
          setApprovalQueue([]);
          setQuestionQueue([]);
          {
            const pending = pendingImmediateRef.current;
            if (pending) {
              pendingImmediateRef.current = null;
              launch(pending.text, pending.files, {
                entry: pending.entry,
                now: true,
                mentions: pending.mentions,
                plan: pending.plan,
              });
            } else if (!abortedRef.current && queueRef.current.length > 0) {
              // A manual stop keeps the queue parked until the user resumes it.
              flushQueued();
            }
          }
          break;

        case "context":
          if (hasTokenUsage(event)) {
            runUsageSeenRef.current = true;
            commitLiveStream(clearLiveMeter(liveStreamRef.current));
          }
          setSessionStats((stats) => foldSessionStats(stats, event));
          // Usage can arrive after `done` already settled the row, so target
          // the newest assistant instead of only the live one. A late note
          // never opens a new turn. Once the row is settled with metrics
          // (including a `done` fallback), skip so the same totals are not
          // counted twice.
          setEntries((previous) =>
            withLatestAssistant(previous, (assistant) => applyContextUsage(assistant, event)),
          );
          break;

        case "turn-end":
          break;

        case "app-open": {
          const key = event.app?.app?.key;
          const openRecord = event.app
            ? appOpenRecordForEvent(
                resolveAppRecord(event.app),
                event.source,
              )
            : event.app;
          if (event.source === "worker") {
            // Worker SSE never carries a ticket. POST /api/apps/open for this
            // client's Origin. Do not consume a user request queue entry or
            // remount another instance's iframe. Auto-refresh skips opening
            // tabs, so this RPC is the only way the pane leaves「请求启动…」.
            if (openRecord) {
              const current = appPlatformRef.current;
              const plan = planWorkerAppOpenTicket(
                current.open,
                current.selectedKey,
                openRecord,
                createAppInstanceId(),
              );
              dispatchApps({
                type: "opened",
                record: openRecord,
                source: "worker",
                awaitingTicket: plan.needsTicket || undefined,
                ...(plan.isNewTab ? { instanceId: plan.instanceId } : {}),
              });
              if (plan.needsTicket) {
                void requestAppTicket({
                  appKey: openRecord.app.key,
                  instanceId: plan.instanceId,
                  existing: true,
                });
              }
            }
          } else {
            const matched = key
              ? consumePendingAppOpenEvent(pendingAppOpensRef.current, key)
              : null;
            if (matched) pendingAppOpensRef.current = matched.entries;
            // A closed tab or previous node's late SSE must not reopen a tab.
            if (matched?.discard) break;
            if (!matched?.entry) {
              // Another client opened this app locally. The process already
              // runs on the host; do not steal this client's page.
              break;
            }
            dispatchApps({
              type: "opened",
              record: openRecord,
              instanceId: matched.entry.instanceId,
              awaitingTicket: matched.awaitingRpc || undefined,
            });
          }
          setLaunchpadOpen(false);
          setAppsActionError(null);
          setAppPaneVisible(true);
          dispatchPreview({ type: "select", id: null });
          break;
        }

        case "app-list":
          dispatchApps({ type: "catalog", apps: event.apps ?? [] });
          break;

        case "app-state-changed":
          dispatchApps({ type: "summary", summary: event.app });
          if (event.app?.status && event.app.status !== "running") {
            setAppActivity((cache) =>
              clearAppActivity(cache, event.app.key),
            );
          }
          break;

        case "app-activity": {
          const appKey = event.app_key;
          const activity = event.event;
          if (appKey && activity) {
            setAppActivity((cache) =>
              applyAppActivity(cache, appKey, activity),
            );
          }
          break;
        }

        case "app-message": {
          const record = normalizeAppMessageRecord(event.message);
          if (record) {
            setEntries((previous) => addAppMessageEntry(previous, record));
          }
          break;
        }
      }
    },
    [
      controller,
      draftTasks,
      flushDeltas,
      scheduleFlush,
      launch,
      flushQueued,
      attachAppProxy,
      compactionJobError,
      commitLiveStream,
      requestAppTicket,
    ],
  );
  handleEventRef.current = handleEvent;

  useEffect(
    () => () => {
      if (frameRef.current !== null) {
        window.cancelAnimationFrame(frameRef.current);
        frameRef.current = null;
      }
    },
    [],
  );

  // Switching node or disconnecting clears every node-scoped view/cache; late
  // results from the previous generation are dropped by the controller guards.
  useEffect(() => {
    if (frameRef.current !== null) {
      window.cancelAnimationFrame(frameRef.current);
      frameRef.current = null;
    }
    pendingDeltasRef.current = [];
    olderAbortRef.current?.abort();
    olderAbortRef.current = null;
    composerMetaAbortRef.current?.abort();
    composerMetaAbortRef.current = null;
    setEntries([]);
    setSchedules([]);
    setSessionStats(EMPTY_SESSION_STATS);
    commitLiveStream(EMPTY_LIVE_STREAM);
    commitQueue([]);
    setRunning(false);
    setApprovalQueue([]);
    setQuestionQueue([]);
    setPlanReviewQueue([]);
    setMode({ active: false, pending: false });
    setSkills([]);
    setLaunchpadOpen(false);
    setHistoryState(EMPTY_RESOURCE_LOAD_STATE);
    setAppsState(EMPTY_RESOURCE_LOAD_STATE);
    setAppsActionError(null);
    setSubscriptionError(null);
    setTaskView(null);
    setAppActivity({});
    dispatchApps({ type: "reset" });
    dispatchPreview({ type: "clear" });
    setDialogPreview(null);
    pendingAppOpensRef.current = [];
    closedAppTabsRef.current.clear();
    if (transport.isTauri) {
      void desktop.appProxyClear(null, null).catch(() => {});
    }
    tasksFocusSeqRef.current = emptyTasksFocusSeqState();
    setSseStatus("idle");
    setConnectionError(null);
    hasOlderRef.current = false;
    olderBeforeSeqRef.current = null;
    olderLoadingRef.current = false;
    olderWarmedRef.current = false;
    pinFollow();
    setHasOlder(false);
    setLoadingOlder(false);
    sidebarAbortRef.current?.abort();
    sidebarAbortRef.current = null;
    sidebarOlderAbortRef.current?.abort();
    sidebarOlderAbortRef.current = null;
    sidebarHasMoreRef.current = false;
    sidebarBeforeIdRef.current = null;
    sidebarOlderLoadingRef.current = false;
    draftTasks.reset();
    setSidebarTasks([]);
    setSidebarTotal(0);
    setSidebarHasMore(false);
    setSidebarLoading(false);
    setSidebarLoadingOlder(false);
    return () => {
      olderAbortRef.current?.abort();
      olderAbortRef.current = null;
      composerMetaAbortRef.current?.abort();
      composerMetaAbortRef.current = null;
      sidebarAbortRef.current?.abort();
      sidebarAbortRef.current = null;
      sidebarOlderAbortRef.current?.abort();
      sidebarOlderAbortRef.current = null;
      draftTasks.reset();
    };
  }, [commitLiveStream, commitQueue, draftTasks, generation, pinFollow]);

  useEffect(() => {
    const current = transport.getConnection();
    if (
      !connectionReady ||
      !connectionAllowsChat(current) ||
      transport.getConnectionGeneration() !== generation
    ) {
      controller.stop();
      return;
    }
    controller.start(generation);
    return () => controller.stop();
  }, [connectionReady, controller, generation]);

  useEffect(() => {
    if (!connectionReady) return;
    void loadComposerMeta();
  }, [loadComposerMeta, connectionReady, generation]);

  useEffect(() => {
    if (!connectionReady) return;
    const currentGeneration = transport.getConnectionGeneration();
    sidebarAbortRef.current?.abort();
    const requestController = new AbortController();
    sidebarAbortRef.current = requestController;
    setSidebarLoading(true);
    const alive = () =>
      !requestController.signal.aborted &&
      transport.getConnectionGeneration() === currentGeneration;
    void transport
      .taskList(null, { signal: requestController.signal })
      .then((page) => {
        if (!alive()) return;
        draftTasks.track(page.tasks);
        setSidebarTasks((previous) => mergeTaskCards(page.tasks, previous));
        setSidebarTotal(page.total);
        sidebarHasMoreRef.current = page.hasMore;
        sidebarBeforeIdRef.current = page.beforeId;
        setSidebarHasMore(page.hasMore);
      })
      .catch(() => {})
      .finally(() => {
        if (sidebarAbortRef.current === requestController) {
          sidebarAbortRef.current = null;
          setSidebarLoading(false);
        }
      });
    return () => {
      requestController.abort();
      if (sidebarAbortRef.current === requestController) {
        sidebarAbortRef.current = null;
      }
    };
  }, [connectionReady, draftTasks, generation]);

  useEffect(() => {
    if (!running) return;
    setNow(Date.now());
    const timer = window.setInterval(() => setNow(Date.now()), 1000);
    return () => window.clearInterval(timer);
  }, [running]);

  // A run that has stopped must never keep an empty live assistant on screen.
  // The row painted by launch() while running stays untouched because the
  // effect skips while the run is active.
  useEffect(() => {
    if (running) return;
    setEntries((previous) => dropEmptyLiveAssistants(previous));
  }, [running]);

  // Page `window.open` / `target=_blank` inside the AppPane webview is denied
  // as an OS window; the shell emits the URL so it becomes a Browser tab.
  useEffect(() => {
    if (!transport.isTauri) return;
    let disposed = false;
    let unlisten: (() => void) | null = null;
    void import("@tauri-apps/api/event")
      .then(({ listen }) =>
        listen<{ url?: string }>("desktop-open-url", (event) => {
          if (disposed) return;
          const url = event.payload?.url;
          if (typeof url !== "string" || !url) return;
          void transport.openUrl(url).catch(() => {});
        }),
      )
      .then((stop) => {
        if (disposed) stop();
        else unlisten = stop;
      })
      .catch(() => {});
    return () => {
      disposed = true;
      unlisten?.();
    };
  }, []);

  // A confirmed desktop screenshot arrives as a name + id; Rust keeps the
  // encoded PNG until the main window collects it over binary IPC. Timestamped
  // names keep two captures distinct.
  useEffect(() => {
    if (!transport.isTauri) return;
    let disposed = false;
    let unlisten: (() => void) | null = null;
    void import("@tauri-apps/api/event")
      .then(({ listen }) =>
        listen<{ name: string; id: string }>("screenshot-captured", (event) => {
          if (disposed) return;
          const { name, id } = event.payload;
          if (!name || !id) return;
          void takeScreenshotCrop(id)
            .then((bytes) => {
              if (disposed) return;
              const file = new File([bytes], name, { type: "image/png" });
              if (ingestTaskAttachment(file)) return;
              setFiles((current) => appendUniqueAttachment(current, file));
            })
            .catch((cause) => {
              console.error("screenshot: cannot collect the crop", cause);
            });
        }),
      )
      .then((stop) => {
        if (disposed) stop();
        else unlisten = stop;
      })
      .catch(() => {});
    return () => {
      disposed = true;
      unlisten?.();
    };
  }, []);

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

  const deliver = (
    text: string,
    picked: File[],
    refs: WorkspaceMention[],
    alternate: boolean,
    plan = false,
  ) => {
    if (!text && picked.length === 0 && refs.length === 0) {
      // Enter on an empty composer resumes a parked queue after a stop.
      if (!running && queueRef.current.length > 0) flushQueued();
      return;
    }
    if (running && question) {
      // A relayed worker question does not take the composer hostage. Sending
      // wakes that worker with `unanswered: ignored`; the message then follows
      // the normal busy-send strategy.
      const mode = alternate ? (busySend === "queue" ? "now" : "queue") : busySend;
      const entry = userEntry(text, picked, { plan });
      setDraft("");
      setFiles([]);
      setMentions([]);
      setQuotes([]);
      pinFollow();
      scheduleTranscriptFollow();
      setQuestionQueue([]);
      if (mode === "now") {
        beginImmediate(text, picked, entry, refs, plan);
        return;
      }
      // Queue semantics: the backend resolves the question, then keeps this
      // message in its external inbox until the aborted-free lead turn ends.
      controller.noteTranscriptMutation();
      setEntries((previous) => [...previous, entry]);
      transport.send(text, picked, refs, false, plan).catch(() => {
        controller.noteTranscriptMutation();
        setEntries((previous) =>
          previous.filter((item) => item.id !== entry.id),
        );
        setDraft(text);
        setFiles(picked);
        setMentions(refs);
      });
      return;
    }
    if (running && alternate && queueRef.current.length > 0) {
      // Cmd/Ctrl+Enter interjects the whole queue (plus the current draft)
      // instead of waiting for the live run to finish.
      if (text || picked.length > 0 || refs.length > 0) {
        enqueue(text, picked, refs, plan);
      }
      interjectQueue();
      return;
    }
    if (running) {
      // Cmd/Ctrl+Enter uses the other choice; Enter and the send button use
      // the saved preference.
      const mode = alternate ? (busySend === "queue" ? "now" : "queue") : busySend;
      if (mode === "now") {
        // Another immediate message is already waiting for the aborted run.
        if (pendingImmediateRef.current) {
          enqueue(text, picked, refs, plan);
          return;
        }
        // Paint the message right away; it is handed to the backend once the
        // aborted turn reports `done`, so it starts a fresh run instead of
        // becoming a follow-up.
        const entry = userEntry(text, picked, { plan });
        setDraft("");
        setFiles([]);
        setMentions([]);
        setQuotes([]);
        pinFollow();
        scheduleTranscriptFollow();
        beginImmediate(text, picked, entry, refs, plan);
        return;
      }
      enqueue(text, picked, refs, plan);
      return;
    }
    launch(text, picked, { mentions: refs, plan });
  };

  const submit = (alternate = false, override?: string) => {
    const text = override ?? draft;
    const command = parseModeCommand(text);
    if (command) {
      // `/plan`, `/plan off` and `/agent` are composer gestures, never user
      // messages. A body after `/plan` still goes out as this turn's prompt,
      // after the mode request has been acknowledged.
      setDraft("");
      setMentions([]);
      if (!command.text.trim()) {
        // `/agent` while Agent is already active (or `/plan` while already in
        // Plan) is a no-op gesture: clear the draft, do not resend the mode.
        if (mode.active === command.active) {
          setFocusSignal((value) => value + 1);
          return;
        }
        void changeMode(command.active);
        setFocusSignal((value) => value + 1);
        return;
      }
      const picked = files;
      const prefixedQuotes = quotes;
      setQuotes([]);
      setFiles([]);
      void (async () => {
        if (mode.active !== command.active) await changeMode(command.active);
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
      // `/compact` is a background composer command, never a user message. It
      // never changes running/sending/stopping or queues the next chat message.
      setDraft("");
      setMentions([]);
      setQuotes([]);
      setFocusSignal((value) => value + 1);
      if (compact.usage) {
        controller.noteTranscriptMutation();
        setEntries((previous) => [
          ...previous,
          compactErrorEntry(t("composer.compactUsage")),
        ]);
        return;
      }
      void transport
        .compact()
        .then((result) => {
          if (!result.jobId) return;
          const job: CompactionJobView = {
            id: result.jobId,
            source: "manual",
            trigger: "manual",
            status: result.status,
          };
          controller.noteTranscriptMutation();
          setEntries((previous) =>
            applyCompactJob(
              previous,
              job,
              compactionJobError(job),
              liveAssistantIndex(previous),
            ),
          );
        })
        .catch((error) => {
          const raw = (error as Error).message || String(error);
          const message = compactCommandError(t, raw);
          controller.noteTranscriptMutation();
          setEntries((previous) => [...previous, compactErrorEntry(message)]);
        });
      return;
    }

    const pendingMode = modeRequestRef.current;
    if (pendingMode) {
      // A mode switch picked just before sending must land before the backend
      // starts the run, otherwise the first step uses the previous policy.
      void pendingMode.finally(() =>
        deliver(quotedText, picked, extracted.mentions, alternate),
      );
      return;
    }
    deliver(quotedText, picked, extracted.mentions, alternate);
  };

  const stop = () => {
    if (!running) return;
    abortedRef.current = true;
    setQuestionQueue([]);
    setEntries((previous) => settleLiveAssistants(previous, "aborted"));
    void transport.abort();
  };

  const answerApproval = useCallback(
    (allowed: boolean, always = false) => {
      const request = approval;
      if (!request || answeredApprovalRef.current === request.requestId) return;
      answeredApprovalRef.current = request.requestId;
      setApprovalQueue((queue) => queue.filter((item) => item.requestId !== request.requestId));
      setFocusSignal((value) => value + 1);
      transport.answerApproval(request.requestId, allowed, allowed && always).catch(() => {
        // The run may have been aborted; nothing else to announce.
      });
    },
    [approval],
  );

  const answerPlanReview = useCallback(
    (approved: boolean, feedback?: string) => {
      const request = planReview;
      if (!request) return;
      setPlanReviewQueue((queue) => queue.slice(1));
      // Approving ends Plan immediately; revising or closing keeps the current
      // mode so the composer can show its plan chip and the next message stays
      // in Plan.
      setMode((current) => ({
        active: approved ? false : current.active,
        pending: false,
      }));
      transport.answerPlanReview(request.requestId, approved, feedback).catch(() => {
        setPlanReviewQueue((queue) => [request, ...queue]);
      });
    },
    [planReview],
  );

  const changeMode = useCallback((active: boolean) => {
    const request = transport
      .setMode(active)
      .then((next) => {
        setMode(next);
      })
      .catch(() => {
        // Keep the previous chip when the backend rejects the switch.
      });
    modeRequestRef.current = request;
    void request.finally(() => {
      if (modeRequestRef.current === request) modeRequestRef.current = null;
    });
    return request;
  }, []);

  const answerQuestion = useCallback(
    (answers: QuestionAnswer[]) => {
      const request = question;
      if (!request || answeredQuestionRef.current === request.requestId) return;
      answeredQuestionRef.current = request.requestId;
      setQuestionQueue((queue) =>
        queue.filter((item) => item.requestId !== request.requestId),
      );
      setFocusSignal((value) => value + 1);
      controller.noteTranscriptMutation();
      setEntries((previous) =>
        withLatestAssistant(previous, (assistant) =>
          settleQuestionAsk(assistant, answers),
        ),
      );
      transport.answerQuestion(request.requestId, answers).catch(() => {
        // The run may have been aborted; nothing else to announce.
      });
    },
    [controller, question],
  );

  const cancelQuestion = useCallback(() => {
    const request = question;
    if (!request || answeredQuestionRef.current === request.requestId) return;
    answeredQuestionRef.current = request.requestId;
    setQuestionQueue((queue) =>
      queue.filter((item) => item.requestId !== request.requestId),
    );
    setFocusSignal((value) => value + 1);
    controller.noteTranscriptMutation();
    setEntries((previous) =>
      withLatestAssistant(previous, (assistant) =>
        settleQuestionAsk(assistant, null),
      ),
    );
    transport.cancelQuestion(request.requestId).catch(() => {
      // The run may have been aborted; nothing else to announce.
    });
  }, [controller, question]);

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

  /**
   * Send one queued message immediately. A live run is interrupted and the
   * message starts a fresh turn; an idle session simply starts that turn now.
   */
  const sendQueued = useCallback(
    (id: string) => {
      const message = queueRef.current.find((item) => item.id === id);
      if (!message) return;
      if (running && pendingImmediateRef.current) return;
      commitQueue(queueRef.current.filter((item) => item.id !== id));
      const entry = userEntry(message.text, message.files, {
        id: message.id,
        timestamp: message.createdAt,
        plan: message.plan,
      });
      if (!running) {
        launch(message.text, message.files, {
          entry,
          keepDraft: true,
          mentions: message.mentions,
          plan: message.plan,
        });
        return;
      }
      pinFollow();
      scheduleTranscriptFollow();
      beginImmediate(message.text, message.files, entry, message.mentions, message.plan);
    },
    [beginImmediate, commitQueue, launch, pinFollow, running, scheduleTranscriptFollow],
  );

  const loadOlder = useCallback(async () => {
    if (!hasOlderRef.current || olderLoadingRef.current) return;
    const before = olderBeforeSeqRef.current;
    if (before == null) return;
    const generation = transport.getConnectionGeneration();
    olderLoadingRef.current = true;
    setLoadingOlder(true);
    olderAbortRef.current?.abort();
    const requestController = new AbortController();
    olderAbortRef.current = requestController;
    const alive = () =>
      !requestController.signal.aborted &&
      transport.getConnectionGeneration() === generation;
    try {
      const page = await transport.historyOlder(before, {
        signal: requestController.signal,
      });
      if (!alive()) return;
      const converted = historyToEntries(
        { ...page, schedules },
        `older-${before}`,
      );
      if (converted.entries.length > 0) {
        controller.noteTranscriptMutation();
        // Capture the viewport right before the prepend, then restore the
        // offset by the height the page added.
        const node = transcriptRef.current;
        scrollAdjustRef.current = {
          height: node?.scrollHeight ?? 0,
          top: node?.scrollTop ?? 0,
        };
        setEntries((previous) =>
          normalizeCompactRows([...converted.entries, ...previous]),
        );
      }
      hasOlderRef.current = Boolean(page.hasMore && page.beforeSeq != null);
      olderBeforeSeqRef.current = page.beforeSeq ?? null;
      setHasOlder(hasOlderRef.current);
    } catch {
      // Leave the cursor untouched so the next approach to the top retries.
    } finally {
      if (olderAbortRef.current === requestController) {
        olderAbortRef.current = null;
        olderLoadingRef.current = false;
        setLoadingOlder(false);
      }
    }
  }, [controller, schedules]);

  const loadOlderTasks = useCallback(async () => {
    if (!sidebarHasMoreRef.current || sidebarOlderLoadingRef.current) return;
    const before = sidebarBeforeIdRef.current;
    if (before == null) return;
    const currentGeneration = transport.getConnectionGeneration();
    sidebarOlderLoadingRef.current = true;
    setSidebarLoadingOlder(true);
    sidebarOlderAbortRef.current?.abort();
    const requestController = new AbortController();
    sidebarOlderAbortRef.current = requestController;
    const alive = () =>
      !requestController.signal.aborted &&
      transport.getConnectionGeneration() === currentGeneration;
    try {
      const page = await transport.taskList(before, {
        signal: requestController.signal,
      });
      if (!alive()) return;
      draftTasks.track(page.tasks);
      setSidebarTasks((previous) => mergeTaskCards(page.tasks, previous));
      setSidebarTotal(page.total);
      sidebarHasMoreRef.current = page.hasMore;
      sidebarBeforeIdRef.current = page.beforeId;
      setSidebarHasMore(page.hasMore);
    } catch {
      // Leave the cursor so scrolling to the bottom retries.
    } finally {
      if (sidebarOlderAbortRef.current === requestController) {
        sidebarOlderAbortRef.current = null;
        sidebarOlderLoadingRef.current = false;
        setSidebarLoadingOlder(false);
      }
    }
  }, [draftTasks]);

  const createTask = async (): Promise<number | null> => {
    const currentGeneration = transport.getConnectionGeneration();
    try {
      const created = await transport.createTask(t("tasklist.newTitle"));
      if (transport.getConnectionGeneration() !== currentGeneration) return null;
      draftTasks.track([created.task]);
      const known = sidebarTasks.some((item) => item.taskId === created.taskId);
      setSidebarTasks((previous) => mergeTaskCards(previous, [created.task]));
      if (!known && !created.reused) setSidebarTotal((total) => total + 1);
      openTask(created.taskId, taskCardHint(created.task));
      // The overlay drawer would cover the composer it just focused.
      if (sidebarOverlayActive()) {
        saveTaskSidebarOpen(false);
        setTaskSidebarOpen(false);
      }
      setTaskFocusRequest((value) => value + 1);
      return created.taskId;
    } catch {
      if (transport.getConnectionGeneration() === currentGeneration) {
        toast.error(t("tasklist.newFailed"));
      }
      return null;
    }
  };

  useLayoutEffect(() => {
    const node = transcriptRef.current;
    const pending = scrollAdjustRef.current;
    if (pending && node) {
      scrollAdjustRef.current = null;
      if (followRef.current) {
        // Prepend while following: skip the restore jump so its scroll event
        // cannot look like the user moved away from the latest row.
        scrollTranscriptTo();
      } else {
        scrollTranscriptTo(pending.top + (node.scrollHeight - pending.height));
      }
    } else if (followRef.current) {
      // Any list growth (streaming text, task cards, reports, app messages)
      // pins the transcript when the user is already following the bottom.
      scrollTranscriptTo();
    }
    // Warm one extra page after boot (user is still at the latest turn), then
    // keep two viewports of slack so scrolling up never waits on the fetch.
    if (!node || !hasOlderRef.current || olderLoadingRef.current) return;
    if (!olderWarmedRef.current || needsOlderBuffer(node)) {
      olderWarmedRef.current = true;
      void loadOlder();
    }
  }, [entries, loadOlder, scrollTranscriptTo]);

  // First paint of the restored history must land on the latest message.
  // Late layout (composer draft, images, fonts) keeps changing the viewport,
  // so repeat the jump for a moment unless the user has already scrolled away.
  const historyStickRef = useRef(false);
  useLayoutEffect(() => {
    if (!loaded) {
      historyStickRef.current = false;
      return;
    }
    if (historyStickRef.current) return;
    // Empty/skeleton first paint is already at the fold; wait for rows so the
    // jump consumes composer padding instead of sticking to a short scroller.
    if (entries.length === 0) return;
    historyStickRef.current = true;
    return stickOnOpen();
  }, [loaded, entries.length, stickOnOpen]);

  const handleScroll = () => {
    if (handleFollowScroll() === "pin") return;
    const node = transcriptRef.current;
    if (node && needsOlderBuffer(node) && hasOlderRef.current) void loadOlder();
  };

  const jumpToRound = (id: string) => {
    const node = transcriptRef.current?.querySelector(
      `[data-entry-id="${CSS.escape(id)}"]`,
    );
    if (!(node instanceof HTMLElement)) return;
    releaseFollow();
    node.scrollIntoView({ block: "start", behavior: "smooth" });
  };

  const pickSuggestion = (text: string) => {
    setDraft(text);
    setFocusSignal((value) => value + 1);
  };

  const latestUserId = [...entries]
    .reverse()
    .find((entry) => entry.kind === "user")?.id;
  const latestAssistantId = [...entries]
    .reverse()
    .find((entry) => entry.kind === "assistant")?.id;

  if (!connectionReady) {
    return (
      <TranscriptPreferencesProvider
        value={{ transcriptView, collapseTiming, foldedReplies, codeBlockCollapsed }}
      >
        <div className="app">
          {transport.isTauri ? (
            <header className="topbar" {...dragRegion} onDoubleClick={onTopbarDoubleClick}>
              <div className="brand topbar-drag" />
              <div className="topbar-actions">
                <WindowControls />
              </div>
            </header>
          ) : null}
          <ConnectionPanel
            open
            blocking={true}
            connectionError={connectionError}
            onClose={() => setConnectionsOpen(false)}
            lanReauth={lanReauth}
            onLanReauthConsumed={() => setLanReauth(null)}
            session={desktopSession}
            onOpenAuth={openAuthSettings}
          />
        </div>
        <SettingsDialog
          open={settingsOpen}
          initialSection={settingsSection}
          session={desktopSession}
          onOpenChange={(nextOpen) => setSettingsOpen(nextOpen)}
          onOpenLogin={() => {
            // Already on the full-screen login gate: only close Settings and
            // reset the "Other ways" subpage; never open an overlay layer.
            desktopSession.showOtherConnections(false);
            setSettingsOpen(false);
          }}
        />
      </TranscriptPreferencesProvider>
    );
  }

  const sourceCopy = connectionSourceCopy(connection);
  const sourceText = sourceCopy
    ? locale === "en"
      ? sourceCopy.en
      : sourceCopy.zh
    : null;
  const disconnectedLabel = locale === "en" ? "Disconnected" : "未连接";
  const unsignedLabel = locale === "en" ? "Not signed in" : "未登录";
  const triggerIdentity = connectionChromeIdentity({
    email: sessionState.user?.email,
    deviceLabel: connection?.label,
    sourceText,
    unsignedLabel,
    disconnectedLabel,
    connected: Boolean(connection),
  });
  const triggerTitle = [
    triggerIdentity.primary,
    triggerIdentity.secondary,
    connection?.origin,
  ]
    .filter(Boolean)
    .join(" · ");

  const previewTabsOpen =
    transport.isTauri && previewMode === "tab" && previewPane.tabs.length > 0;
  const hasPaneTabs = appPlatform.open.length > 0 || previewTabsOpen;
  const appsAvailable = Boolean(capabilities.apps) && capabilities.remoteApps !== false;
  const openLaunchpad = () => {
    setAppsActionError(null);
    setLaunchpadOpen(true);
    void reloadApps();
  };
  const chromeActions = (
    <>
      <button
        type="button"
        className="connection-trigger"
        title={triggerTitle}
        aria-label={locale === "en" ? "Account and device" : "账号与设备"}
        aria-haspopup="dialog"
        aria-expanded={connectionsOpen}
        onClick={() => setConnectionsOpen(true)}
      >
        <span className="connection-trigger-copy">
          {triggerIdentity.secondary ? (
            <span
              className="connection-trigger-status"
              data-status={sseStatus}
            >
              {triggerIdentity.secondary}
            </span>
          ) : null}
          <span className="connection-trigger-label">{triggerIdentity.primary}</span>
        </span>
      </button>
      {/* The open rail carries its own entry; keep one reachable while it is collapsed. */}
      {appsAvailable && !taskSidebarOpen ? (
        <button
          type="button"
          className="settings-trigger"
          aria-label={t("apps.launchpad")}
          title={t("apps.launchpad")}
          aria-haspopup="dialog"
          aria-expanded={launchpadOpen}
          onClick={openLaunchpad}
        >
          <LayoutGrid size={15} strokeWidth={1.5} aria-hidden="true" />
        </button>
      ) : null}
      <button
        type="button"
        className="settings-trigger"
        aria-label={t("app.settings")}
        title={t("app.settings")}
        aria-haspopup="dialog"
        aria-expanded={settingsOpen}
        onClick={() => openSettings("appearance")}
      >
        <Settings size={15} strokeWidth={1.5} aria-hidden="true" />
      </button>
    </>
  );
  const paneToggle = hasPaneTabs ? (
    <button
      type="button"
      className="settings-trigger"
      aria-label={appPaneVisible ? t("apps.hidePane") : t("apps.showPane")}
      title={appPaneVisible ? t("apps.hidePane") : t("apps.showPane")}
      aria-pressed={appPaneVisible}
      onClick={() => setAppPaneVisible((value) => !value)}
    >
      {appPaneVisible ? (
        <PanelRightClose size={15} strokeWidth={1.5} aria-hidden="true" />
      ) : (
        <PanelRight size={15} strokeWidth={1.5} aria-hidden="true" />
      )}
    </button>
  ) : null;

  return (
    <TranscriptPreferencesProvider
      value={{ transcriptView, collapseTiming, foldedReplies, codeBlockCollapsed }}
    >
      <CitationSourcesProvider sessionKey={connection?.id ?? "disconnected"}>
      <TaskViewProvider active={taskView} onOpen={openTask} onClose={closeTask}>
      <PreviewPaneProvider openPreview={openPreview}>
      <div className="app">
      <header className="topbar" {...dragRegion} onDoubleClick={onTopbarDoubleClick}>
        <button
          type="button"
          className="settings-trigger"
          aria-label={
            taskSidebarOpen ? t("tasklist.hideSidebar") : t("tasklist.showSidebar")
          }
          title={
            taskSidebarOpen ? t("tasklist.hideSidebar") : t("tasklist.showSidebar")
          }
          aria-expanded={taskSidebarOpen}
          aria-controls={taskSidebarOpen ? "task-sidebar" : undefined}
          onClick={() => {
            setTaskSidebarOpen((current) => {
              const next = !current;
              saveTaskSidebarOpen(next);
              return next;
            });
          }}
        >
          {taskSidebarOpen ? (
            <PanelLeftClose size={15} strokeWidth={1.5} aria-hidden="true" />
          ) : (
            <PanelLeft size={15} strokeWidth={1.5} aria-hidden="true" />
          )}
        </button>
        <div className="topbar-drag" />
        <div className="topbar-actions">
          {taskSidebarOpen ? null : chromeActions}
          {paneToggle}
          {transport.isTauri ? <WindowControls /> : null}
        </div>
      </header>

      <div
        className={`app-body${taskSidebarOpen ? " has-task-sidebar" : ""}${(appPlatform.open.length > 0 || previewTabsOpen) && appPaneVisible ? " has-app-pane" : ""}`}
      >
        <TaskSidebarHost
          open={taskSidebarOpen}
          onOpenChange={(next) => {
            saveTaskSidebarOpen(next);
            setTaskSidebarOpen(next);
          }}
        >
          <TaskSidebar
            tasks={sidebarTasks}
            total={sidebarTotal}
            selectedId={taskView?.taskId ?? null}
            onOpen={(taskId) => {
              const row = sidebarTasks.find((item) => item.taskId === taskId);
              openTask(taskId, row ? taskCardHint(row) : undefined);
            }}
            onOpenMain={closeTask}
            onOpenApps={appsAvailable ? openLaunchpad : undefined}
            appsOpen={launchpadOpen}
            onCreate={createTask}
            chrome={taskSidebarOpen ? chromeActions : undefined}
            hasMore={sidebarHasMore}
            loading={sidebarLoading}
            loadingOlder={sidebarLoadingOlder}
            onLoadOlder={loadOlderTasks}
          />
        </TaskSidebarHost>
        <div className="chat-pane" data-task-view={taskView ? "" : undefined}>
          {taskView ? null : (
            <header ref={headerRef} className="chat-overlay-header">
              <h1 className="attachment-preview-title">{t("tasklist.mainAgent")}</h1>
              <span className="chat-header-agent">{t("tasklist.mainAgentName")}</span>
            </header>
          )}
          <div ref={viewportRef} className="chat-viewport" hidden={Boolean(taskView)}>
      <main
        id="transcript"
        className="transcript"
        ref={transcriptRef}
        onScroll={handleScroll}
      >
        <div id="messages" className="column" ref={messagesRef}>
          {subscriptionError ? (
            <div className="transcript-error" role="alert">
              <span>
                {t("app.subscriptionFailed", { message: subscriptionError })}
              </span>
            </div>
          ) : null}
          {!loaded && historyError && !historyState.loading ? (
            <div className="transcript-error" role="alert">
              <span>{historyError}</span>
              <button
                type="button"
                className="transcript-retry-btn"
                onClick={() => void controller.retryHistory()}
              >
                {t("history.retry")}
              </button>
            </div>
          ) : null}
          {!loaded && !historyError ? (
            <TranscriptSkeleton label={t("app.loading")} />
          ) : null}
          {loaded && historyError ? (
            <div className="transcript-error" role="alert">
              <span>{historyError}</span>
              <button
                type="button"
                className="transcript-retry-btn"
                onClick={() => void controller.retryHistory()}
              >
                {t("history.retry")}
              </button>
            </div>
          ) : null}
          {loaded && !historyError && entries.length === 0 ? (
            <EmptyState onPick={pickSuggestion} />
          ) : null}
          {entries.map((entry, index) => {
            const history = entry.id.startsWith("history-");
            if (entry.kind === "user") {
              return (
                <UserRow
                  key={entry.id}
                  entry={entry}
                  latest={entry.id === latestUserId}
                  history={history}
                />
              );
            }
            if (entry.kind === "reminder") {
              return <ReminderRow key={entry.id} entry={entry} history={history} />;
            }
            if (entry.kind === "compact") {
              return <CompactRow key={entry.id} entry={entry} />;
            }
            const stale = entries
              .slice(index + 1)
              .some((item) => item.kind === "user");
            const live = entry.live && !entry.finalized && !stale;
            const displayEntry =
              stale && (entry.live || !entry.finalized)
                ? { ...entry, live: false, finalized: true }
                : entry;
            return (
              <AssistantView
                key={entry.id}
                entry={displayEntry}
                latest={entry.id === latestAssistantId}
                history={history}
                onOpenApp={openApp}
                apps={appPlatform.apps}
                sessionTasks={sidebarTasks}
                autoSpeak={autoTts}
                // Settled turns ignore the clock, so the memoized view and its
                // Markdown skip the once-per-second timer re-render entirely.
                now={live ? now : 0}
              />
            );
          })}
        </div>
      </main>

            {taskView ? null : (
              <TurnRail
                entries={entries}
                scrollRef={transcriptRef}
                onJump={jumpToRound}
                onLoadOlder={loadOlder}
                hasOlder={hasOlder}
                loadingOlder={loadingOlder}
              />
            )}
            {!taskView && showBack ? (
              <div className="back-bottom">
                <button type="button" aria-label={t("app.backToBottom")} onClick={backToBottom}>
                  <ArrowDown size={16} strokeWidth={1.75} aria-hidden="true" />
                </button>
              </div>
            ) : null}
          </div>

      {taskView ? (
        <TaskPreview
          key={taskView.taskId}
          taskId={taskView.taskId}
          hint={taskView.hint}
          card={sidebarTasks.find((item) => item.taskId === taskView.taskId)}
          focusRequest={taskFocusRequest}
          onDraftStarted={draftTasks.started}
          layout="pane"
          approval={surfaceApproval}
          pendingApproval={approvalPending}
          onAnswerApproval={answerApproval}
          onClose={closeTask}
          onOpenLibrary={(id) => {
            closeTask();
            handleOpenLibraryTask(id);
          }}
          autoAsrSend={autoAsrSend}
        />
      ) : (
        <>
      <div ref={composerRef} className="chat-overlay-footer">
      <Composer
        running={running}
        value={draft}
        files={files}
        mentions={mentions}
        quotes={quotes}
        queue={queue}
        busySend={busySend}
        skills={skills}
        stats={sessionStats}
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
        approval={surfaceApproval}
        pendingApproval={approvalPending}
        onAnswerApproval={answerApproval}
        planReview={planReview}
        onAnswerPlanReview={answerPlanReview}
        question={question}
        onAnswerQuestion={answerQuestion}
        onCancelQuestion={cancelQuestion}
        planActive={mode.active}
        onEnterPlan={() => void changeMode(true)}
        onExitPlan={() => void changeMode(false)}
        autoAsrSend={autoAsrSend}
      />
      </div>
      <CitationPanelHost />
        </>
      )}
        </div>
        {appPlatform.open.length > 0 || previewTabsOpen ? (
          <AppPane
            records={appPlatform.open}
            previewTabs={previewTabsOpen ? previewPane.tabs : []}
            selectedKey={
              previewTabsOpen
                ? (previewPane.selectedId ?? appPlatform.selectedKey)
                : appPlatform.selectedKey
            }
            visible={appPaneVisible}
            activity={appActivity}
            ratio={appPlatform.splitRatio}
            onRatioChange={changeAppSplitRatio}
            onRatioCommit={commitAppSplitRatio}
            onSelect={selectPaneTab}
            onCloseTab={closeAppTab}
            onClosePreview={closePreviewTab}
            onRefresh={refreshApp}
            onOpenTaskPreview={handleOpenTaskPreview}
            onOpenKnowledgeImport={handleOpenKnowledgeImport}
            onOpenLibraryTask={handleOpenLibraryTask}
            pendingKnowledgeImport={knowledgeImportRequest}
            pendingLibraryTask={libraryTaskRequest}
          />
        ) : null}
        {dialogPreview ? (
          <FilePreview
            layout="dialog"
            name={dialogPreview.name}
            size={dialogPreview.size}
            src={dialogPreview.src}
            file={dialogPreview.file}
            path={dialogPreview.path}
            mime={dialogPreview.mime}
            content={dialogPreview.content}
            onClose={() => setDialogPreview(null)}
          />
        ) : null}
      </div>

      <CuaFloatLayer activeTaskIds={appTasks} />

      <QuoteSelection
        onQuote={(text) => setQuotes((current) => [...current, text])}
      />

      <ConnectionPanel
        open={connectionsOpen}
        overSettings={settingsOpen && connectionsOpen}
        connectionError={connectionError}
        onClose={() => setConnectionsOpen(false)}
        lanReauth={lanReauth}
        onLanReauthConsumed={() => setLanReauth(null)}
        session={desktopSession}
        onOpenAuth={openAuthSettings}
      />

      <SettingsDialog
        open={settingsOpen}
        initialSection={settingsSection}
        session={desktopSession}
        onSettingsSaved={applyTranscriptSettings}
        onOpenChange={(open) => {
          setSettingsOpen(open);
          if (!open) void loadComposerMeta();
        }}
        onOpenLogin={() => {
          desktopSession.showOtherConnections(false);
          setConnectionsOpen(true);
        }}
      />

      <AppsLaunchpad
        open={launchpadOpen}
        apps={appPlatform.apps}
        diagnostics={appPlatform.diagnostics}
        loading={appsLoading}
        error={appsError}
        tasks={appTasks}
        onClose={() => setLaunchpadOpen(false)}
        onReload={reloadApps}
        onOpenApp={(key) => {
          void launchApp(key);
        }}
      />
      </div>
      </PreviewPaneProvider>
      </TaskViewProvider>
      </CitationSourcesProvider>
    </TranscriptPreferencesProvider>
  );
}

/** Caption glyphs share one 10×10 box so min / max / close sit on the same optical center. */
function WindowCaptionIcon({
  name,
}: {
  name: "minimize" | "maximize" | "restore" | "close";
}) {
  return (
    <svg
      viewBox="0 0 10 10"
      width="10"
      height="10"
      fill="none"
      stroke="currentColor"
      strokeWidth="1.25"
      strokeLinecap="round"
      strokeLinejoin="round"
      aria-hidden="true"
    >
      {name === "minimize" ? (
        <path d="M1.75 5h6.5" />
      ) : name === "maximize" ? (
        <rect x="1.75" y="1.75" width="6.5" height="6.5" rx="0.5" />
      ) : name === "restore" ? (
        <>
          <path d="M3.5 1.75h4.75v4.75" />
          <rect x="1.75" y="3.5" width="4.75" height="4.75" rx="0.4" />
        </>
      ) : (
        <path d="M2.2 2.2l5.6 5.6M7.8 2.2l-5.6 5.6" />
      )}
    </svg>
  );
}

function WindowControls() {
  const { t } = useLocale();
  const [maximized, setMaximized] = useState(false);
  const [fullscreen, setFullscreen] = useState(false);
  const [chrome, setChrome] = useState({
    radius: 0,
    squareWhenMaximized: false,
    nativeCaptionButtons: document.documentElement.classList.contains("tauri-macos"),
  });

  // Rust owns the radius: DWM on Windows, AppKit generation on macOS, 0 on
  // Linux. Until the command resolves (or if it fails) both CSS variables stay
  // at 0px, which matches the square web build.
  useEffect(() => {
    const root = document.documentElement;
    let disposed = false;
    void invoke<{
      radius: number;
      squareWhenMaximized: boolean;
      nativeCaptionButtons: boolean;
    }>("window_chrome")
      .then((value) => {
        if (disposed) return;
        root.style.setProperty("--window-chrome-radius", `${value.radius}px`);
        root.classList.toggle("tauri-macos", value.nativeCaptionButtons);
        setChrome(value);
      })
      .catch(() => {});

    return () => {
      disposed = true;
      root.style.removeProperty("--window-chrome-radius");
    };
  }, []);

  // Windows drops its rounded corners when maximized; every platform drops
  // them in native fullscreen. macOS zoom keeps the native radius.
  useEffect(() => {
    const square = fullscreen || (chrome.squareWhenMaximized && maximized);
    document.documentElement.style.setProperty(
      "--window-radius",
      `${square ? 0 : chrome.radius}px`,
    );
  }, [chrome.radius, chrome.squareWhenMaximized, fullscreen, maximized]);

  useEffect(() => {
    const win = getCurrentWindow();
    let disposed = false;
    let unlisten: (() => void) | null = null;

    const sync = () => {
      void Promise.all([win.isMaximized(), win.isFullscreen()])
        .then(([isMaximized, isFullscreen]) => {
          if (disposed) return;
          setMaximized(isMaximized);
          setFullscreen(isFullscreen);
        })
        .catch(() => {});
    };

    sync();
    win
      .onResized(sync)
      .then((fn) => {
        if (disposed) fn();
        else unlisten = fn;
      })
      .catch(() => {});

    return () => {
      disposed = true;
      unlisten?.();
    };
  }, []);

  const win = getCurrentWindow();

  if (chrome.nativeCaptionButtons) return null;

  return (
    <div className="window-controls">
      <span className="window-controls-rule" aria-hidden="true" />
      <button
        type="button"
        className="window-btn"
        aria-label={t("window.minimize")}
        title={t("window.minimize")}
        onClick={() => void win.minimize()}
      >
        <WindowCaptionIcon name="minimize" />
      </button>
      <button
        type="button"
        className="window-btn"
        aria-label={maximized ? t("window.restore") : t("window.maximize")}
        title={maximized ? t("window.restore") : t("window.maximize")}
        onClick={() => void win.toggleMaximize()}
      >
        <WindowCaptionIcon name={maximized ? "restore" : "maximize"} />
      </button>
      <button
        type="button"
        className="window-btn window-btn-close"
        aria-label={t("window.close")}
        title={t("window.close")}
        onClick={() => void win.close()}
      >
        <WindowCaptionIcon name="close" />
      </button>
    </div>
  );
}

function EmptyState({ onPick }: { onPick: (text: string) => void }) {
  const { t } = useLocale();
  return (
    <section className="empty">
      <div className="empty-mark" aria-hidden="true">
        <BrandMark size={58} />
      </div>
      <div className="empty-title">{t("empty.title")}</div>
      <div className="empty-sub">{t("empty.sub")}</div>
      <div className="suggestions">
        {SUGGESTION_KEYS.map((key) => {
          const text = t(key);
          return (
            <button key={key} type="button" className="suggestion" onClick={() => onPick(text)}>
              {text}
            </button>
          );
        })}
      </div>
    </section>
  );
}
