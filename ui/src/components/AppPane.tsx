import { useEffect, useLayoutEffect, useRef, useState } from "react";
import type { KeyboardEvent, MouseEvent, PointerEvent } from "react";
import {
  FileCode2,
  FileImage,
  FileText,
  Music,
  Puzzle,
  RefreshCw,
  Video,
  X,
} from "lucide-react";
import {
  BROWSER_APP_KEY,
  KNOWLEDGE_APP_KEY,
  LIBRARY_APP_KEY,
  TASKS_APP_KEY,
  appErrorMessage,
  appVisibilityMessage,
  gatewayOriginFromUrl,
  shouldAutoRecoverAppProxy,
  shouldUseDesktopAppProxy,
  isDevApp,
  launchErrorReasonKey,
  launchIframeKey,
  localizedAppText,
  parseOpenKnowledgeImportMessage,
  parseOpenLibraryTaskMessage,
  parseTasksPreviewMessage,
  freezeLaunchFrameSrc,
  APP_PANE_FRAME_SANDBOX,
  APP_PROXY_STALL_MS,
  resolveAppPaneLaunch,
  visibleAppProxyPhase,
  withLaunchAppearance,
  shouldAutoRefreshAppLaunch,
  shouldDeliverLaunchTicket,
  splitRatioForKey,
  splitRatioFromPointer,
  tasksActiveMessage,
  type AppActivityCache,
  type AppTabRecord,
  type TasksOpenTaskPreview,
} from "../apps";
import type { AppActivityEvent } from "../types";
import { detectChatFontSize } from "../lib/chatFont";
import { useLocale } from "../lib/locale";
import { AppPaneSkeleton } from "../lib/skeleton";
import { useTheme } from "../lib/theme";
import { previewKind } from "../preview";
import { isPreviewTabId, type PreviewTab } from "../lib/previewPane";
import { transport } from "../transport";
import { BuiltInAppIcon } from "./BuiltInAppIcon";
import { FilePreview } from "./FilePreview";

export interface AppPaneProps {
  records: AppTabRecord[];
  /** File/image previews sharing this pane's tab strip. */
  previewTabs?: PreviewTab[];
  /** Selected instanceId or `preview:` id; every instance keeps its own tab. */
  selectedKey: string | null;
  /** Hidden keeps the aside and all iframes mounted for instant re-show. */
  visible?: boolean;
  /** Host-side cache of public worker-tool activity keyed by app.key. */
  activity?: Record<string, AppActivityCache>;
  /** Split ratio 0.25–0.75; the chat column keeps the remainder. */
  ratio: number;
  onRatioChange: (ratio: number) => void;
  onRatioCommit: (ratio: number) => void;
  onSelect: (instanceId: string) => void;
  onCloseTab: (instanceId: string) => void;
  onClosePreview?: (id: string) => void;
  onRefresh?: (instanceId: string) => Promise<void> | void;
  /** Validated Tasks iframe request; `recordUrl` is only kept in memory. */
  onOpenTaskPreview?: (
    preview: TasksOpenTaskPreview & { recordUrl: string },
  ) => void;
  /** Validated Library request to open Knowledge with one artifact. */
  onOpenKnowledgeImport?: (artifactId: string) => void;
  /** Validated Tasks request to open Library filtered to one task. */
  onOpenLibraryTask?: (taskId: number) => void;
  /** Pending cross-app navigation requests to deliver to an open iframe. */
  pendingKnowledgeImport?: { artifactId: string; nonce: number } | null;
  pendingLibraryTask?: { taskId: number; nonce: number } | null;
}

function isMiddleButton(event: { button: number }) {
  return event.button === 1;
}

function closeTabOnMiddleClick(
  event: MouseEvent<HTMLElement>,
  close: () => void,
) {
  if (!isMiddleButton(event)) return;
  event.preventDefault();
  event.stopPropagation();
  close();
}

function frameOrigin(
  record: Pick<AppTabRecord, "launch_url" | "url" | "proxy">,
): string | null {
  return (
    gatewayOriginFromUrl(record.proxy?.launchUrl ?? "") ??
    record.proxy?.origin ??
    gatewayOriginFromUrl(record.launch_url) ??
    gatewayOriginFromUrl(record.url)
  );
}

function actualFrameOrigin(
  frame: HTMLIFrameElement | undefined,
  record: Pick<AppTabRecord, "launch_url" | "url" | "proxy">,
): string | null {
  const fromSrc = frame?.src ? gatewayOriginFromUrl(frame.src) : null;
  return fromSrc ?? frameOrigin(record);
}

function ticketTargetOrigin(
  frame: HTMLIFrameElement | undefined,
  record: Pick<AppTabRecord, "launch_url" | "url" | "proxy">,
): string | null {
  return actualFrameOrigin(frame, record);
}

/**
 * Right-hand app pane with one tab per open app instance. Every instance keeps
 * its own iframe mounted (hidden when not selected) so switching tabs preserves
 * state. Iframe src is only ever the backend-returned gateway URL; closing a
 * tab hides its pane without stopping the app runtime.
 */
function PreviewTabIcon({ tab }: { tab: PreviewTab }) {
  const kind = previewKind(tab.name, tab.mime ?? tab.file?.type ?? "");
  if (kind === "image") return <FileImage size={13} strokeWidth={1.75} />;
  if (kind === "video") return <Video size={13} strokeWidth={1.75} />;
  if (kind === "audio") return <Music size={13} strokeWidth={1.75} />;
  if (kind === "text") return <FileCode2 size={13} strokeWidth={1.75} />;
  return <FileText size={13} strokeWidth={1.75} />;
}

function activityEvent(
  cache: AppActivityCache | undefined,
): AppActivityEvent | null {
  if (!cache) return null;
  if (cache.active.length > 0) return cache.active[cache.active.length - 1];
  return cache.recent[0] ?? null;
}

function activityDetailText(
  event: AppActivityEvent,
  t: (key: string, params?: Record<string, string | number>) => string,
): string {
  const detail = event.detail;
  if (!detail) return "";
  const parts: string[] = [];
  if (event.phase === "failed" || event.phase === "cancelled") {
    if (typeof detail.code === "string" && detail.code) parts.push(detail.code);
    return parts.join(" · ");
  }
  if (
    typeof detail.lineBegin === "number" &&
    typeof detail.lineEnd === "number" &&
    typeof detail.totalLines === "number"
  ) {
    parts.push(
      t(detail.truncated ? "apps.activity.readTruncated" : "apps.activity.read", {
        begin: detail.lineBegin + 1,
        end: detail.lineEnd,
        total: detail.totalLines,
      }),
    );
  } else if (typeof detail.submitted === "boolean") {
    parts.push(
      t(
        detail.submitted
          ? "apps.activity.writeSubmitted"
          : "apps.activity.writeUnsubmitted",
      ),
    );
  }
  if (typeof detail.alive === "boolean") {
    parts.push(t(detail.alive ? "apps.activity.alive" : "apps.activity.exited"));
  }
  return parts.join(" · ");
}

export function AppPane({
  records,
  previewTabs = [],
  selectedKey,
  visible = true,
  activity,
  ratio,
  onRatioChange,
  onRatioCommit,
  onSelect,
  onCloseTab,
  onClosePreview,
  onRefresh,
  onOpenTaskPreview,
  onOpenKnowledgeImport,
  onOpenLibraryTask,
  pendingKnowledgeImport,
  pendingLibraryTask,
}: AppPaneProps) {
  const { t, locale } = useLocale();
  const { theme, palette } = useTheme();
  const appearanceRef = useRef({
    theme,
    palette,
    locale,
    fontSize: detectChatFontSize(),
  });
  appearanceRef.current = {
    theme,
    palette,
    locale,
    fontSize: detectChatFontSize(),
  };
  const wrapRef = useRef<HTMLElement>(null);
  const dragRectRef = useRef<{
    left: number;
    width: number;
  } | null>(null);
  const latestRatioRef = useRef(ratio);
  latestRatioRef.current = ratio;
  const [dragging, setDragging] = useState(false);
  const [nonces, setNonces] = useState<Record<string, number>>({});
  const [errors, setErrors] = useState<Record<string, string | null>>({});
  const [refreshingKey, setRefreshingKey] = useState<string | null>(null);
  // Live iframe elements keyed by instanceId. Refreshing replaces the element
  // (nonce key), so stale frames are removed/replaced and never validate.
  const frameRefs = useRef<Map<string, HTMLIFrameElement>>(new Map());
  // Frame element that already received a launch ticket per instance. New
  // frames (refresh remount) get a fresh delivery chance; the same frame
  // never receives a second ticket.
  const sentTicketsRef = useRef<Map<string, HTMLIFrameElement>>(new Map());
  const stallTimersRef = useRef<
    Map<string, { key: string; timer: ReturnType<typeof setTimeout> }>
  >(new Map());
  /** First themed launch URL per instance+nonce; later theme changes must not remount. */
  const frozenSrcRef = useRef<Map<string, string>>(new Map());
  const recordsRef = useRef(records);
  const selectedKeyRef = useRef(selectedKey);
  const onOpenTaskPreviewRef = useRef(onOpenTaskPreview);
  const onOpenKnowledgeImportRef = useRef(onOpenKnowledgeImport);
  const onOpenLibraryTaskRef = useRef(onOpenLibraryTask);
  recordsRef.current = records;
  selectedKeyRef.current = selectedKey;
  onOpenTaskPreviewRef.current = onOpenTaskPreview;
  onOpenKnowledgeImportRef.current = onOpenKnowledgeImport;
  onOpenLibraryTaskRef.current = onOpenLibraryTask;

  // Clear stale launch/refresh errors only for the instance whose ticket state
  // changed (new ticket or a new in-flight open), never for unrelated tabs.
  const launchSignaturesRef = useRef<Record<string, string>>({});
  useEffect(() => {
    const previous = launchSignaturesRef.current;
    const next: Record<string, string> = {};
    const changedIds: string[] = [];
    for (const record of records) {
      const signature = `${record.launch_ticket ?? ""}|${record.opening ? "1" : "0"}`;
      if (
        Object.prototype.hasOwnProperty.call(previous, record.instanceId) &&
        previous[record.instanceId] !== signature
      ) {
        changedIds.push(record.instanceId);
      }
      next[record.instanceId] = signature;
    }
    launchSignaturesRef.current = next;
    if (changedIds.length === 0) return;
    setErrors((value) => {
      if (!changedIds.some((id) => value[id])) return value;
      const updated = { ...value };
      for (const id of changedIds) updated[id] = null;
      return updated;
    });
  }, [records]);

  const sendLaunchTicket = (
    record: AppTabRecord,
    options?: { repeat?: boolean },
  ) => {
    const ticket = record.launch_ticket;
    const frame = frameRefs.current.get(record.instanceId);
    const targetOrigin = ticketTargetOrigin(frame, record);
    if (!ticket || !targetOrigin || !frame?.contentWindow) return;
    if (
      !shouldDeliverLaunchTicket(
        sentTicketsRef.current.get(record.instanceId),
        frame,
        options,
      )
    ) {
      return;
    }
    try {
      frame.contentWindow.postMessage(
        {
          type: "xgrass.launch.ticket",
          ticket,
          appearance: appearanceRef.current,
        },
        targetOrigin,
      );
    } catch {
      // Invalid/unloaded frame: retry on the next ready announcement.
      return;
    }
    // Record only after a successful post so a dropped frame can be retried.
    sentTicketsRef.current.set(record.instanceId, frame);
  };

  const sendsActiveMessage = (key: string) =>
    key === TASKS_APP_KEY || key === LIBRARY_APP_KEY || key === KNOWLEDGE_APP_KEY;

  const sendTasksActive = (record: AppTabRecord, active: boolean) => {
    if (!record.app.builtin || !sendsActiveMessage(record.app.key)) return false;
    const frame = frameRefs.current.get(record.instanceId);
    const origin = actualFrameOrigin(frame, record);
    if (!origin) return false;
    if (!frame || !frame.contentWindow) return false;
    try {
      frame.contentWindow.postMessage(tasksActiveMessage(active), origin);
    } catch {
      // Invalid/unloaded frame: activation is display-only, never access.
    }
    return true;
  };

  const sendAppVisibility = (record: AppTabRecord, active: boolean) => {
    if (!record.app.builtin || record.app.key !== BROWSER_APP_KEY) return;
    const frame = frameRefs.current.get(record.instanceId);
    const origin = actualFrameOrigin(frame, record);
    if (!origin || !frame?.contentWindow) return;
    try {
      frame.contentWindow.postMessage(appVisibilityMessage(active), origin);
    } catch {
      // Unloaded frame: the Browser UI re-reads document visibility on load.
    }
  };

  const deliveredNavigationRef = useRef<Set<string>>(new Set());
  const sendPendingNavigation = (record: AppTabRecord, force = false) => {
    if (!record.app.builtin) return;
    const frame = frameRefs.current.get(record.instanceId);
    const origin = actualFrameOrigin(frame, record);
    if (!origin || !frame?.contentWindow) return;
    if (
      record.app.key === KNOWLEDGE_APP_KEY &&
      pendingKnowledgeImport
    ) {
      const key = `k:${record.instanceId}:${pendingKnowledgeImport.nonce}`;
      if (!force && deliveredNavigationRef.current.has(key)) return;
      deliveredNavigationRef.current.add(key);
      try {
        frame.contentWindow.postMessage(
          {
            type: "xgrass.knowledgePendingArtifact",
            artifactId: pendingKnowledgeImport.artifactId,
          },
          origin,
        );
      } catch {
        deliveredNavigationRef.current.delete(key);
      }
    }
    if (record.app.key === LIBRARY_APP_KEY && pendingLibraryTask) {
      const key = `l:${record.instanceId}:${pendingLibraryTask.nonce}`;
      if (!force && deliveredNavigationRef.current.has(key)) return;
      deliveredNavigationRef.current.add(key);
      try {
        frame.contentWindow.postMessage(
          {
            type: "xgrass.openLibraryTask",
            taskId: pendingLibraryTask.taskId,
          },
          origin,
        );
      } catch {
        deliveredNavigationRef.current.delete(key);
      }
    }
  };

  useEffect(() => {
    for (const record of records) {
      if (!record.app.builtin) continue;
      if (
        record.app.key !== KNOWLEDGE_APP_KEY &&
        record.app.key !== LIBRARY_APP_KEY
      ) {
        continue;
      }
      sendPendingNavigation(record);
    }
  }, [records, selectedKey, visible, pendingKnowledgeImport, pendingLibraryTask]);

  // Activation follows the selected instance and is re-sent on frame load.
  useEffect(() => {
    for (const record of records) {
      if (!record.app.builtin || !sendsActiveMessage(record.app.key)) continue;
      const frame = frameRefs.current.get(record.instanceId);
      const origin = actualFrameOrigin(frame, record);
      if (!origin) continue;
      if (!frame || !frame.contentWindow) continue;
      try {
        frame.contentWindow.postMessage(
          tasksActiveMessage(record.instanceId === selectedKey),
          origin,
        );
      } catch {
        // ignore unloaded frame
      }
    }
    for (const record of records) {
      if (!record.app.builtin || record.app.key !== BROWSER_APP_KEY) continue;
      sendAppVisibility(
        record,
        Boolean(visible) && record.instanceId === selectedKey,
      );
    }
  }, [records, selectedKey, visible]);

  // Host-side preview bridge: only the selected, live, builtin release:tasks
  // iframe from the expected gateway origin may request a preview. Also
  // delivers the one-time app launch ticket to the isolated launch page.
  // Layout effect attaches the listener before the launch iframe can run its
  // first script, and the launch page repeats ready until a ticket arrives.
  useLayoutEffect(() => {
    const onMessage = (event: MessageEvent) => {
      const data: unknown = event.data;
      if (data && typeof data === "object" && "type" in data) {
        const kind = (data as { type?: unknown }).type;
        if (kind === "xgrass.launch.ready" || kind === "xgrass.launch.error") {
          const pending = () =>
            recordsRef.current.filter(
              (candidate) =>
                Boolean(candidate.launch_ticket) &&
                candidate.proxy?.phase !== "loaded" &&
                candidate.proxy?.phase !== "failed",
            );
          let record = recordsRef.current.find((candidate) => {
            const frame = frameRefs.current.get(candidate.instanceId);
            return frame?.contentWindow === event.source;
          });
          if (!record) {
            record = recordsRef.current.find((candidate) => {
              const frame = frameRefs.current.get(candidate.instanceId);
              const origin = ticketTargetOrigin(frame, candidate);
              return origin !== null && origin === event.origin;
            });
          }
          if (!record) {
            const waiting = pending();
            if (waiting.length === 1) record = waiting[0];
          }
          if (!record) return;
          if (kind === "xgrass.launch.error") {
            const body = data as { code?: unknown };
            // Never echo launch-page message text (it can carry URLs/query
            // fragments); map the error code to localized copy instead.
            setErrors((value) => ({
              ...value,
              [record.instanceId]: t(launchErrorReasonKey(body.code)),
            }));
            return;
          }
          sendLaunchTicket(record, { repeat: true });
          return;
        }
      }
      const selected = recordsRef.current.find(
        (record) => record.instanceId === selectedKeyRef.current,
      );
      if (!selected) return;
      const frame = frameRefs.current.get(selected.instanceId);
      const messageContext = {
        selected: true,
        record: selected,
        expectedSource: frame?.contentWindow ?? null,
        expectedOrigin: actualFrameOrigin(frame, selected),
      };
      const messageEvent = {
        source: event.source,
        origin: event.origin,
        data: event.data,
      };
      const parsed = parseTasksPreviewMessage(messageEvent, messageContext);
      if (parsed) {
        onOpenTaskPreviewRef.current?.({
          ...parsed,
          recordUrl: selected.url,
        });
        return;
      }
      const knowledgeImport = parseOpenKnowledgeImportMessage(
        messageEvent,
        messageContext,
      );
      if (knowledgeImport) {
        onOpenKnowledgeImportRef.current?.(knowledgeImport.artifactId);
        return;
      }
      const libraryTaskId = parseOpenLibraryTaskMessage(
        messageEvent,
        messageContext,
      );
      if (libraryTaskId !== null) {
        onOpenLibraryTaskRef.current?.(libraryTaskId);
      }
    };
    window.addEventListener("message", onMessage);
    return () => window.removeEventListener("message", onMessage);
  }, []);

  useLayoutEffect(() => {
    for (const record of records) {
      if (!record.launch_ticket) continue;
      if (
        record.proxy &&
        (record.proxy.phase === "loaded" || record.proxy.phase === "failed")
      ) {
        continue;
      }
      sendLaunchTicket(record, { repeat: true });
    }
  }, [records]);

  useEffect(() => {
    const ping = () => {
      for (const record of recordsRef.current) {
        if (!record.launch_ticket) continue;
        const phase = record.proxy?.phase;
        if (phase === "loaded" || phase === "failed") continue;
        sendLaunchTicket(record, { repeat: true });
      }
    };
    ping();
    const timer = window.setInterval(ping, 400);
    return () => window.clearInterval(timer);
  }, []);

  useEffect(() => {
    const seen = new Set<string>();
    for (const record of records) {
      seen.add(record.instanceId);
      const phase = record.proxy?.phase;
      if (phase !== "establishing" && phase !== "loading") {
        const prev = stallTimersRef.current.get(record.instanceId);
        if (prev) {
          clearTimeout(prev.timer);
          stallTimersRef.current.delete(record.instanceId);
        }
        continue;
      }
      const key = `${record.proxy?.handle}:${record.proxy?.launchSeq}:${phase}`;
      const prev = stallTimersRef.current.get(record.instanceId);
      if (prev?.key === key) continue;
      if (prev) clearTimeout(prev.timer);
      const instanceId = record.instanceId;
      const handle = record.proxy?.handle;
      const launchSeq = record.proxy?.launchSeq;
      const timer = setTimeout(() => {
        const current = recordsRef.current.find(
          (item) => item.instanceId === instanceId,
        );
        if (
          !current?.proxy ||
          current.proxy.handle !== handle ||
          current.proxy.launchSeq !== launchSeq ||
          current.proxy.phase !== phase
        ) {
          return;
        }
        setErrors((value) => ({
          ...value,
          [instanceId]: t("apps.proxyError.timeout"),
        }));
      }, APP_PROXY_STALL_MS[phase]);
      stallTimersRef.current.set(instanceId, { key, timer });
    }
    for (const instanceId of [...stallTimersRef.current.keys()]) {
      if (seen.has(instanceId)) continue;
      const prev = stallTimersRef.current.get(instanceId);
      if (prev) clearTimeout(prev.timer);
      stallTimersRef.current.delete(instanceId);
    }
  }, [records, t]);

  const refresh = async (instanceId: string) => {
    if (refreshingKey) return;
    setRefreshingKey(instanceId);
    setErrors((value) => ({ ...value, [instanceId]: null }));
    try {
      await onRefresh?.(instanceId);
      setNonces((value) => ({
        ...value,
        [instanceId]: (value[instanceId] ?? 0) + 1,
      }));
    } catch (failure) {
      setErrors((value) => ({
        ...value,
        [instanceId]: t("apps.openFailed", {
          message: appErrorMessage(failure),
        }),
      }));
    } finally {
      setRefreshingKey(null);
    }
  };

  // A selected, visible tab without a usable launch ticket (for example one
  // left behind by a hot UI update) asks the host for a fresh ticket once.
  // Dedupe by instanceId so a failed or slow refresh can never loop.
  const autoRefreshAttemptedRef = useRef<Set<string>>(new Set());
  useEffect(() => {
    if (!visible || refreshingKey !== null || !onRefresh) return;
    if (selectedKey !== null && isPreviewTabId(selectedKey)) return;
    const selected =
      records.find((record) => record.instanceId === selectedKey) ?? records[0];
    if (!selected) return;
    if (
      !shouldAutoRefreshAppLaunch(selected, {
        selected: true,
        visible,
        attempted: autoRefreshAttemptedRef.current.has(selected.instanceId),
        refreshing: refreshingKey !== null,
      })
    ) {
      return;
    }
    autoRefreshAttemptedRef.current.add(selected.instanceId);
    void refresh(selected.instanceId);
  }, [records, selectedKey, visible, refreshingKey, onRefresh, t]);

  // A failed native proxy gets at most one automatic recovery attempt; manual
  // retry stays available and always requests a fresh ticket.
  const autoRecoverAttemptedRef = useRef<Set<string>>(new Set());
  useEffect(() => {
    if (!visible || refreshingKey !== null || !onRefresh) return;
    if (selectedKey !== null && isPreviewTabId(selectedKey)) return;
    const selected =
      records.find((record) => record.instanceId === selectedKey) ?? records[0];
    if (!selected) return;
    if (
      !shouldAutoRecoverAppProxy(selected, {
        selected: true,
        visible,
        attempted: autoRecoverAttemptedRef.current.has(selected.instanceId),
        refreshing: refreshingKey !== null,
      })
    ) {
      return;
    }
    autoRecoverAttemptedRef.current.add(selected.instanceId);
    void refresh(selected.instanceId);
  }, [records, selectedKey, visible, refreshingKey, onRefresh]);

  useEffect(() => {
    if (!visible || refreshingKey !== null || !onRefresh) return;
    for (const record of records) {
      if (!errors[record.instanceId]) continue;
      const phase = record.proxy?.phase;
      if (phase !== "establishing" && phase !== "loading") continue;
      if (autoRecoverAttemptedRef.current.has(record.instanceId)) continue;
      autoRecoverAttemptedRef.current.add(record.instanceId);
      void refresh(record.instanceId);
    }
  }, [errors, records, visible, refreshingKey, onRefresh]);

  const previewSelected =
    selectedKey !== null && previewTabs.some((tab) => tab.id === selectedKey);
  const current = previewSelected
    ? undefined
    : records.find((record) => record.instanceId === selectedKey) ?? records[0];
  if (!current && previewTabs.length === 0) return null;
  const currentKey = current?.instanceId ?? "";
  const requireProxy = shouldUseDesktopAppProxy(
    transport.isTauri,
    transport.getConnection(),
  );
  const currentEvent = current
    ? activityEvent(activity?.[current.app.key])
    : null;
  const currentDetail = currentEvent
    ? activityDetailText(currentEvent, (key, params) => t(key, params))
    : "";
  const currentPhase =
    currentEvent && currentEvent.phase === "started"
      ? "running"
      : currentEvent?.phase ?? null;

  const beginDrag = (event: PointerEvent<HTMLDivElement>) => {
    if (event.button !== 0) return;
    const body = wrapRef.current?.parentElement;
    if (!body) return;
    const rect = body.getBoundingClientRect();
    if (rect.width <= 0) return;
    event.preventDefault();
    event.currentTarget.setPointerCapture(event.pointerId);
    dragRectRef.current = { left: rect.left, width: rect.width };
    setDragging(true);
  };

  const moveDrag = (event: PointerEvent<HTMLDivElement>) => {
    const rect = dragRectRef.current;
    if (!rect) return;
    const next = splitRatioFromPointer(event.clientX, rect.left, rect.width);
    latestRatioRef.current = next;
    onRatioChange(next);
  };

  const endDrag = (event: PointerEvent<HTMLDivElement>) => {
    if (!dragRectRef.current) return;
    dragRectRef.current = null;
    if (event.currentTarget.hasPointerCapture(event.pointerId)) {
      event.currentTarget.releasePointerCapture(event.pointerId);
    }
    setDragging(false);
    onRatioCommit(latestRatioRef.current);
  };

  const onKeyDown = (event: KeyboardEvent<HTMLDivElement>) => {
    const next = splitRatioForKey(ratio, event.key);
    if (next === null) return;
    event.preventDefault();
    latestRatioRef.current = next;
    onRatioChange(next);
    onRatioCommit(next);
  };

  return (
    <aside
      ref={wrapRef}
      className="app-pane-wrap"
      data-hidden={visible ? undefined : "true"}
      data-dragging={dragging || undefined}
      style={{
        width: `${Math.round(ratio * 1000) / 10}%`,
        display: visible ? undefined : "none",
      }}
    >
      <div
        className="app-pane-resizer"
        role="separator"
        aria-orientation="vertical"
        aria-label={t("apps.resizer")}
        aria-valuemin={25}
        aria-valuemax={75}
        aria-valuenow={Math.round(ratio * 100)}
        tabIndex={0}
        onPointerDown={beginDrag}
        onPointerMove={moveDrag}
        onPointerUp={endDrag}
        onPointerCancel={endDrag}
        onKeyDown={onKeyDown}
      />
      <section className="app-pane" aria-label={t("apps.panel")}>
        <header className="app-pane-head">
          <div
            className="app-pane-tabs"
            role="tablist"
            aria-label={t("apps.tabs")}
          >
            {records.map((record) => {
              const instanceId = record.instanceId;
              const selected = instanceId === selectedKey;
              const dev = isDevApp(record.app);
              const appName = localizedAppText(record.app, locale).name;
              return (
                <div
                  key={instanceId}
                  className="app-pane-tab"
                  data-selected={selected || undefined}
                  role="presentation"
                  onMouseDown={(event) => {
                    if (isMiddleButton(event)) event.preventDefault();
                  }}
                  onAuxClick={(event) =>
                    closeTabOnMiddleClick(event, () => onCloseTab(instanceId))
                  }
                >
                  <button
                    type="button"
                    role="tab"
                    aria-selected={selected}
                    className="app-pane-tab-main"
                    title={t("apps.switchTo", { name: appName })}
                    onClick={() => onSelect(instanceId)}
                  >
                    <span className="app-pane-tab-icon" aria-hidden="true">
                      <BuiltInAppIcon
                        app={record.app}
                        appKey={record.app.key}
                        logo={record.app.logo}
                        variant="tab"
                        fallback={<Puzzle size={13} strokeWidth={1.75} />}
                      />
                    </span>
                    <span
                      className="app-pane-tab-name"
                      title={appName}
                    >
                      {appName}
                    </span>
                    {dev ? (
                      <span
                        className="app-pane-channel"
                        data-channel="dev"
                        title={t("apps.dev")}
                      >
                        {t("apps.dev")}
                      </span>
                    ) : null}
                    {activityEvent(activity?.[record.app.key]) ? (
                      <span
                        className="app-pane-tab-activity"
                        data-phase={
                          activityEvent(activity?.[record.app.key])?.phase
                        }
                        aria-hidden="true"
                      />
                    ) : null}
                  </button>
                  <button
                    type="button"
                    className="app-pane-tab-close"
                    aria-label={t("apps.closeTab", {
                      name: appName,
                    })}
                    title={t("apps.closeTab", { name: appName })}
                    onClick={(event) => {
                      event.stopPropagation();
                      onCloseTab(instanceId);
                    }}
                  >
                    <X size={13} strokeWidth={1.9} aria-hidden="true" />
                  </button>
                </div>
              );
            })}
            {previewTabs.map((tab) => {
              const selected = tab.id === selectedKey;
              return (
                <div
                  key={tab.id}
                  className="app-pane-tab"
                  data-selected={selected || undefined}
                  data-kind="preview"
                  role="presentation"
                  onMouseDown={(event) => {
                    if (isMiddleButton(event)) event.preventDefault();
                  }}
                  onAuxClick={(event) =>
                    closeTabOnMiddleClick(event, () => onClosePreview?.(tab.id))
                  }
                >
                  <button
                    type="button"
                    role="tab"
                    aria-selected={selected}
                    className="app-pane-tab-main"
                    title={t("apps.switchTo", { name: tab.name })}
                    onClick={() => onSelect(tab.id)}
                  >
                    <span className="app-pane-tab-icon" aria-hidden="true">
                      <PreviewTabIcon tab={tab} />
                    </span>
                    <span className="app-pane-tab-name" title={tab.name}>
                      {tab.name}
                    </span>
                  </button>
                  <button
                    type="button"
                    className="app-pane-tab-close"
                    aria-label={t("apps.closeTab", { name: tab.name })}
                    title={t("apps.closeTab", { name: tab.name })}
                    onClick={(event) => {
                      event.stopPropagation();
                      onClosePreview?.(tab.id);
                    }}
                  >
                    <X size={13} strokeWidth={1.9} aria-hidden="true" />
                  </button>
                </div>
              );
            })}
          </div>
          {currentEvent ? (
            <div
              className="app-pane-activity"
              data-phase={currentPhase}
              title={currentDetail || undefined}
              role="status"
            >
              <span className="app-pane-activity-label">
                {t(`apps.activity.${currentPhase}`, {
                  server: currentEvent.server,
                  tool: currentEvent.tool,
                })}
              </span>
              {currentDetail ? (
                <span className="app-pane-activity-detail">
                  {currentDetail}
                </span>
              ) : null}
            </div>
          ) : null}
          {current ? (
            <span className="app-pane-actions">
              <button
                type="button"
                className="app-pane-btn"
                aria-label={t("apps.refreshFrame")}
                title={t("apps.refreshFrame")}
                onClick={() => void refresh(currentKey)}
                disabled={refreshingKey !== null}
              >
                <RefreshCw
                  size={15}
                  strokeWidth={1.75}
                  aria-hidden="true"
                  className={refreshingKey === currentKey ? "spin" : undefined}
                />
              </button>
            </span>
          ) : null}
        </header>
        {records.map((record) => {
          const instanceId = record.instanceId;
          const selected = instanceId === selectedKey;
          const launch = resolveAppPaneLaunch(
            record,
            transport.getConnection()?.origin,
            errors[instanceId],
            { requireProxy },
          );
          const frameSrc = freezeLaunchFrameSrc(
            frozenSrcRef.current,
            `${instanceId}:${nonces[instanceId] ?? 0}`,
            launch.frameSrc
              ? withLaunchAppearance(launch.frameSrc, appearanceRef.current)
              : null,
          );
          const reason = launch.error ?? (launch.reasonKey ? t(launch.reasonKey) : null);
          const proxyPhase = visibleAppProxyPhase(record, {
            requireProxy,
            hasFrame: Boolean(frameSrc),
            hasError: Boolean(reason),
          });
          return (
            <div
              key={instanceId}
              className="app-pane-panel"
              role="tabpanel"
              aria-hidden={!selected}
              style={{ display: selected ? "flex" : "none" }}
            >
              {proxyPhase ? (
                <div
                  className="app-pane-proxy-status"
                  data-phase={proxyPhase}
                  role="status"
                >
                  <span>{t(`apps.phase.${proxyPhase}`)}</span>
                  <button
                    type="button"
                    className="app-pane-retry"
                    onClick={() => void refresh(instanceId)}
                    disabled={refreshingKey !== null}
                  >
                    {t("apps.retry")}
                  </button>
                </div>
              ) : null}
              {launch.loading && !frameSrc ? (
                <AppPaneSkeleton label={t("apps.phase.requesting")} />
              ) : null}
              {reason ? (
                <div className="app-pane-error" role="alert">
                  <span>{reason}</span>
                  {launch.retryable ? (
                    <button
                      type="button"
                      className="app-pane-retry"
                      onClick={() => void refresh(instanceId)}
                      disabled={refreshingKey !== null}
                    >
                      {t("apps.retry")}
                    </button>
                  ) : null}
                </div>
              ) : null}
              {frameSrc ? (
                <div className="app-pane-stage">
                  {launch.loading || (record.proxy && record.proxy.phase !== "loaded") ? (
                    <AppPaneSkeleton
                      label={
                        launch.loading
                          ? t("apps.phase.requesting")
                          : t(`apps.phase.${proxyPhase ?? "loading"}`)
                      }
                    />
                  ) : null}
                <iframe
                  key={launchIframeKey(frameSrc, nonces[instanceId])}
                  ref={(node) => {
                    if (node) frameRefs.current.set(instanceId, node);
                    else frameRefs.current.delete(instanceId);
                  }}
                  className="app-pane-frame"
                  src={frameSrc}
                  title={t("apps.frameTitle", {
                    name: localizedAppText(record.app, locale).name,
                  })}
                  sandbox={APP_PANE_FRAME_SANDBOX}
                  referrerPolicy="no-referrer"
                  onLoad={(event) => {
                    const frame = event.currentTarget;
                    if (frameRefs.current.get(instanceId) !== frame) return;
                    // Desktop app documents are cross-origin. A same-origin
                    // shell fallback can never complete the proxy handshake.
                    if (
                      record.proxy &&
                      frame.contentDocument?.location.origin === window.location.origin
                    ) {
                      if (
                        onRefresh && !refreshingKey &&
                        !autoRecoverAttemptedRef.current.has(instanceId)
                      ) {
                        autoRecoverAttemptedRef.current.add(instanceId);
                        void refresh(instanceId);
                      } else {
                        setErrors((value) => ({
                          ...value,
                          [instanceId]: t("apps.launchInvalid"),
                        }));
                      }
                      return;
                    }
                    sendTasksActive(
                      record,
                      record.instanceId === selectedKeyRef.current,
                    );
                    sendAppVisibility(
                      record,
                      Boolean(visible) &&
                        record.instanceId === selectedKeyRef.current,
                    );
                    sendPendingNavigation(record, true);
                    sendLaunchTicket(record, { repeat: true });
                  }}
                />
                </div>
              ) : null}
            </div>
          );
        })}
        {previewTabs.map((tab) => {
          const selected = tab.id === selectedKey;
          return (
            <div
              key={tab.id}
              className="app-pane-panel"
              role="tabpanel"
              aria-hidden={!selected}
              style={{ display: selected ? "flex" : "none" }}
            >
              <FilePreview
                layout="pane"
                active={selected}
                name={tab.name}
                size={tab.size}
                src={tab.src}
                file={tab.file}
                path={tab.path}
                mime={tab.mime}
                content={tab.content}
                onClose={() => onClosePreview?.(tab.id)}
              />
            </div>
          );
        })}
      </section>
    </aside>
  );
}
