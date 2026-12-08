import { useCallback, useEffect, useRef, useState } from "react";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { Maximize2, Minimize2, Minus, Settings, X } from "lucide-react";
import { transport } from "./transport";
import { resolveProviderModels } from "./components/models/providerCatalog";
import { historyToEntries } from "./history";
import type {
  ApprovalAsk,
  AssistantEntry,
  ChatEvent,
  Entry,
  ProvidersPayload,
  QuestionAnswer,
  QuestionAsk,
  ScheduleRecord,
  UserEntry,
} from "./types";
import { AssistantView } from "./components/AssistantView";
import { Composer } from "./components/Composer";
import type { Permission } from "./components/composer/PermissionChip";
import { saveChatFontSize } from "./lib/chatFont";
import { ReminderRow, UserRow } from "./components/UserRow";
import { SettingsDialog } from "./components/SettingsDialog";
import { Icon } from "./icons";
import {
  appendText,
  appendThinking,
  applyContextUsage,
  applyDoneUsage,
  assistantSteps,
  assistantText,
  finishThinking,
  newAssistant,
  pushInject,
  startThinking,
  startTool,
  startTurn,
  uid,
  updateTool,
  withLatestAssistant,
  withLiveAssistant,
} from "./turns";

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

function mergeSchedule(list: ScheduleRecord[], schedule: ScheduleRecord): ScheduleRecord[] {
  const index = list.findIndex((value) => value.id === schedule.id);
  if (index === -1) return [...list, schedule];
  const next = [...list];
  next[index] = schedule;
  return next;
}

const SUGGESTIONS = [
  "创建一个每天 9 点的喝水提醒",
  "看看当前工作区里有什么",
  "帮我写一个 README",
];

const dragRegion = transport.isTauri
  ? ({ "data-tauri-drag-region": true } as const)
  : {};

function normalizePermission(value: string | undefined): Permission {
  return value === "read-only" || value === "danger-full-access"
    ? value
    : "workspace-write";
}

type BusySend = "queue" | "now";

function normalizeBusySend(value: string | undefined | null): BusySend {
  return value === "now" ? "now" : "queue";
}

/** Close the live turn so a queued message can appear below its output. */
function closeLiveTurn(assistant: AssistantEntry): AssistantEntry {
  if (!assistantText(assistant).trim() && assistantSteps(assistant).length === 0) {
    return assistant;
  }
  return {
    ...assistant,
    live: false,
    finalized: true,
    durationMs: Math.max(1, Date.now() - assistant.startedAt),
    stopReason: assistant.error ? "error" : "stop",
  };
}

export default function App() {
  const [entries, setEntries] = useState<Entry[]>([]);
  const [schedules, setSchedules] = useState<ScheduleRecord[]>([]);
  const [draft, setDraft] = useState("");
  const [files, setFiles] = useState<File[]>([]);
  const [running, setRunning] = useState(false);
  const [loaded, setLoaded] = useState(false);
  const [now, setNow] = useState(() => Date.now());
  const [showBack, setShowBack] = useState(false);
  const [focusSignal, setFocusSignal] = useState(0);
  const [settingsOpen, setSettingsOpen] = useState(false);
  const [workdir, setWorkdir] = useState("");
  const [thinking, setThinking] = useState("off");
  const [permission, setPermission] = useState<Permission>("workspace-write");
  const [permissionBusy, setPermissionBusy] = useState(false);
  const [busySend, setBusySend] = useState<BusySend>("queue");
  const [providers, setProviders] = useState<ProvidersPayload | null>(null);
  const [modelBusy, setModelBusy] = useState(false);
  const [thinkingBusy, setThinkingBusy] = useState(false);
  const [approvalQueue, setApprovalQueue] = useState<ApprovalAsk[]>([]);
  const approval = approvalQueue[0] ?? null;
  const [questionQueue, setQuestionQueue] = useState<QuestionAsk[]>([]);
  const question = questionQueue[0] ?? null;

  const transcriptRef = useRef<HTMLDivElement>(null);
  const messagesRef = useRef<HTMLDivElement>(null);
  const followRef = useRef(true);
  const followFrameRef = useRef<number | null>(null);
  const unsubscribeRef = useRef<(() => void) | null>(null);
  // Streaming text/thinking deltas land here and reach React at most once per
  // animation frame. Every non-delta event flushes first so ordering (and the
  // turn's final text) stays exact. Consecutive deltas of the same kind merge,
  // but a text/thinking switch keeps its order so process groups interleave.
  const pendingDeltasRef = useRef<Array<{ kind: "text" | "thinking"; delta: string }>>(
    [],
  );
  const frameRef = useRef<number | null>(null);
  const abortedRef = useRef(false);
  const answeredApprovalRef = useRef<string | null>(null);
  const answeredQuestionRef = useRef<string | null>(null);
  // A busy "send now" message waits for the aborted run's `done` event so the
  // backend never treats it as a queued follow-up.
  const pendingImmediateRef = useRef<{
    text: string;
    files: File[];
    entry: UserEntry;
  } | null>(null);

  const loadComposerMeta = useCallback(async () => {
    try {
      const [settings, loaded] = await Promise.all([
        transport.getSettings(),
        transport.providers(),
      ]);
      setWorkdir(settings.workdir);
      setThinking(settings.thinking);
      setPermission(normalizePermission(settings.permission));
      setBusySend(normalizeBusySend(settings.busySend));
      if (settings.fontSize !== undefined && settings.fontSize !== null) {
        saveChatFontSize(settings.fontSize);
      }
      // A catalog route may store no models of its own. If nothing is
      // selected yet, pick the first inherited id so the composer can send.
      const active = loaded.providers.find(
        (provider) => provider.id === loaded.activeProvider,
      );
      const first = active ? resolveProviderModels(active)[0] : undefined;
      if (active && !loaded.activeModel && first) {
        try {
          setProviders(await transport.selectModel(active.id, first.id));
          return;
        } catch {
          // The inherited list still shows; the user can pick a model.
        }
      }
      setProviders(loaded);
    } catch {
      // The transcript's own boot error already reports a broken backend.
    }
  }, []);

  useEffect(() => {
    void loadComposerMeta();
  }, [loadComposerMeta]);

  const settingsWasOpen = useRef(false);
  useEffect(() => {
    if (settingsOpen) {
      settingsWasOpen.current = true;
      return;
    }
    if (settingsWasOpen.current) {
      settingsWasOpen.current = false;
      void loadComposerMeta();
    }
  }, [settingsOpen, loadComposerMeta]);

  // Transcript follow shares the delta frame: content growth only schedules a
  // scroll write for the next frame, never a layout read per token.
  const scheduleTranscriptFollow = useCallback(() => {
    if (followFrameRef.current !== null) return;
    followFrameRef.current = window.requestAnimationFrame(() => {
      followFrameRef.current = null;
      if (!followRef.current) return;
      const node = transcriptRef.current;
      if (node) node.scrollTop = node.scrollHeight;
    });
  }, []);

  const flushDeltas = useCallback(() => {
    if (frameRef.current !== null) {
      window.cancelAnimationFrame(frameRef.current);
      frameRef.current = null;
    }
    const pending = pendingDeltasRef.current;
    if (pending.length === 0) return;
    pendingDeltasRef.current = [];
    setEntries((previous) =>
      withLiveAssistant(previous, (assistant) => {
        let next = assistant;
        for (const chunk of pending) {
          next =
            chunk.kind === "text"
              ? appendText(next, chunk.delta)
              : appendThinking(next, chunk.delta);
        }
        return next;
      }),
    );
    scheduleTranscriptFollow();
  }, [scheduleTranscriptFollow]);

  const scheduleFlush = useCallback(() => {
    if (frameRef.current !== null) return;
    frameRef.current = window.requestAnimationFrame(() => {
      frameRef.current = null;
      flushDeltas();
    });
  }, [flushDeltas]);

  /**
   * Paint one outgoing user message and hand it to the backend. A queued
   * follow-up closes the live turn first; an immediate run opens a fresh
   * assistant row after the user entry.
   */
  const launch = useCallback(
    (
      text: string,
      picked: File[],
      options: { queued: boolean; entry?: UserEntry; now?: boolean },
    ) => {
      const queued = options.queued;
      const entry: UserEntry =
        options.entry ?? {
          kind: "user",
          id: uid("user"),
          text,
          timestamp: Date.now(),
          attachments: picked.length
            ? picked.map((file) => ({
                name: file.name,
                path: "",
                previewUrl: file.type.startsWith("image/")
                  ? URL.createObjectURL(file)
                  : undefined,
              }))
            : undefined,
          queued,
        };
      setEntries((previous) => {
        if (queued) {
          // A follow-up is admitted after the current turn settles. Close the
          // in-flight assistant entry so its later output can appear below the
          // queued message instead of growing above it.
          const closed = withLiveAssistant(previous, closeLiveTurn, false);
          return [...closed, entry];
        }
        // Paint the turn immediately so a send failure has a row to land on.
        return [...previous, entry, newAssistant()];
      });
      if (!options.entry) {
        setDraft("");
        setFiles([]);
        followRef.current = true;
        setShowBack(false);
        scheduleTranscriptFollow();
      }
      if (!queued) {
        abortedRef.current = false;
        setRunning(true);
        setNow(Date.now());
      }
      transport.send(text, picked, options.now).catch((error) => {
        setFiles((current) => (current.length ? current : picked));
        const message = (error as Error).message || String(error);
        if (!queued) {
          setRunning(false);
        }
        setEntries((previous) => {
          const failed = (assistant: AssistantEntry): AssistantEntry => ({
            ...assistant,
            live: false,
            finalized: true,
            error: message,
            stopReason: "error",
          });
          if (queued) {
            // The failure belongs to the follow-up message, so put its error
            // below that message instead of hijacking the in-flight turn.
            return [...previous, failed(newAssistant())];
          }
          return withLiveAssistant(previous, failed);
        });
      });
    },
    [scheduleTranscriptFollow],
  );

  const handleEvent = useCallback(
    (event: ChatEvent) => {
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
        case "turn-start":
          setRunning(true);
          setNow(Date.now());
          setApprovalQueue([]);
          setQuestionQueue([]);
          abortedRef.current = false;
          setEntries((previous) =>
            withLiveAssistant(previous, (assistant) => startTurn(assistant)),
          );
          break;

        case "thinking-start":
          setEntries((previous) =>
            withLiveAssistant(previous, (assistant) => startThinking(assistant)),
          );
          break;

        case "thinking-end":
          setEntries((previous) =>
            withLiveAssistant(previous, (assistant) => finishThinking(assistant)),
          );
          break;

        case "context-inject":
          setEntries((previous) =>
            withLiveAssistant(previous, (assistant) =>
              pushInject(assistant, {
                kind: "inject",
                id: uid("inject"),
                producer: event.producer,
                label: event.label,
                form: event.form,
                text: event.text,
              }),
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
            },
          ]);
          break;

        case "question-ask":
          answeredQuestionRef.current = null;
          setQuestionQueue((queue) => [
            ...queue,
            {
              requestId: event.request_id,
              questions: event.questions.map((item, itemIndex) => ({
                id: item.id?.trim() || `q${itemIndex + 1}`,
                question: item.question,
                header: item.header ?? "",
                options: item.options ?? [],
                multi_select: Boolean(item.multi_select),
              })),
            },
          ]);
          break;

        case "tool-start":
          setEntries((previous) =>
            withLiveAssistant(previous, (assistant) =>
              startTool(assistant, {
                kind: "tool",
                id: event.tool_call_id,
                name: event.tool_name,
                args: event.args || {},
                content: "",
                isError: false,
                running: true,
                details: null,
              }),
            ),
          );
          break;

        case "tool-update":
          setEntries((previous) =>
            withLiveAssistant(previous, (assistant) =>
              updateTool(assistant, event.tool_call_id, (step) => ({
                ...step,
                content: event.text || step.content,
                args: event.args || step.args,
              })),
            ),
          );
          break;

        case "tool-end": {
          const schedule = scheduleFromDetails(event.details, event.tool_name);
          setEntries((previous) =>
            withLiveAssistant(previous, (assistant) => {
              const next = updateTool(assistant, event.tool_call_id, (step) => ({
                ...step,
                content: event.content || step.content,
                isError: Boolean(event.is_error),
                running: false,
                details: event.details || step.details,
              }));
              return schedule ? addCard(next, schedule) : next;
            }),
          );
          break;
        }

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
                return {
                  ...assistant,
                  live: false,
                  finalized: true,
                  durationMs: Math.max(1, Date.now() - assistant.startedAt),
                  stopReason: assistant.error ? "error" : "stop",
                };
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
            withLiveAssistant(
              previous,
              (assistant) => ({
                ...assistant,
                error: event.message,
              }),
            ),
          );
          break;

        case "done":
          setEntries((previous) =>
            withLiveAssistant(
              previous,
              (assistant) => {
                const produced =
                  assistantText(assistant).trim().length > 0 ||
                  assistantSteps(assistant).some((step) => step.kind === "tool");
                const aborted =
                  abortedRef.current ||
                  Boolean(assistant.error && /abort/i.test(assistant.error));
                const settled: AssistantEntry = {
                  ...assistant,
                  live: false,
                  finalized: true,
                  durationMs:
                    event.duration_ms ?? Math.max(1, Date.now() - assistant.startedAt),
                  stopReason: aborted ? "aborted" : produced || !assistant.error ? "stop" : "error",
                };
                // A backend that puts usage on `done` still gets a metrics row
                // when the per-call `context` note was skipped.
                return applyDoneUsage(settled, event);
              },
              false,
            ),
          );
          setRunning(false);
          setFocusSignal((value) => value + 1);
          setApprovalQueue([]);
          setQuestionQueue([]);
          {
            const pending = pendingImmediateRef.current;
            if (pending) {
              pendingImmediateRef.current = null;
              launch(pending.text, pending.files, {
                queued: false,
                entry: pending.entry,
                now: true,
              });
            }
          }
          break;

        case "context":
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
      }
    },
    [flushDeltas, scheduleFlush, launch],
  );

  useEffect(
    () => () => {
      if (frameRef.current !== null) {
        window.cancelAnimationFrame(frameRef.current);
        frameRef.current = null;
      }
    },
    [],
  );

  useEffect(() => {
    let cancelled = false;
    const boot = async () => {
      try {
        const history = await transport.history();
        if (cancelled) return;
        const converted = historyToEntries(history);
        setEntries(converted.entries);
        setSchedules(converted.schedules);
        setLoaded(true);
        const unsubscribe = await transport.subscribe(handleEvent);
        if (cancelled) {
          unsubscribe();
          return;
        }
        unsubscribeRef.current = unsubscribe;
      } catch {
        if (cancelled) return;
        setLoaded(true);
      }
    };
    void boot();
    return () => {
      cancelled = true;
      unsubscribeRef.current?.();
      unsubscribeRef.current = null;
    };
  }, [handleEvent]);

  useEffect(() => {
    if (!running) return;
    setNow(Date.now());
    const timer = window.setInterval(() => setNow(Date.now()), 1000);
    return () => window.clearInterval(timer);
  }, [running]);

  useEffect(() => {
    const node = messagesRef.current;
    if (!node || typeof ResizeObserver === "undefined") return;
    const observer = new ResizeObserver(scheduleTranscriptFollow);
    observer.observe(node);
    return () => {
      observer.disconnect();
      if (followFrameRef.current !== null) {
        window.cancelAnimationFrame(followFrameRef.current);
        followFrameRef.current = null;
      }
    };
  }, [scheduleTranscriptFollow]);

  const submit = (alternate = false) => {
    const text = draft.trim();
    const picked = files;
    if (!text && picked.length === 0) return;
    if (running) {
      // Cmd/Ctrl+Enter uses the other choice; Enter and the send button use
      // the saved preference.
      const mode = alternate ? (busySend === "queue" ? "now" : "queue") : busySend;
      if (mode === "now") {
        // Another immediate message is already waiting for the aborted run.
        if (pendingImmediateRef.current) {
          launch(text, picked, { queued: true });
          return;
        }
        // Paint the message right away; it is handed to the backend once the
        // aborted turn reports `done`, so it starts a fresh run instead of
        // becoming a follow-up.
        const entry: UserEntry = {
          kind: "user",
          id: uid("user"),
          text,
          timestamp: Date.now(),
          attachments: picked.length
            ? picked.map((file) => ({
                name: file.name,
                path: "",
                previewUrl: file.type.startsWith("image/")
                  ? URL.createObjectURL(file)
                  : undefined,
              }))
            : undefined,
          queued: false,
        };
        setEntries((previous) => [...previous, entry]);
        setDraft("");
        setFiles([]);
        followRef.current = true;
        setShowBack(false);
        scheduleTranscriptFollow();
        pendingImmediateRef.current = { text, files: picked, entry };
        abortedRef.current = true;
        setApprovalQueue([]);
        setQuestionQueue([]);
        void transport.abort().catch(() => {
          // The run may already be idle; fall back to sending immediately so
          // the message is not stranded.
          const pending = pendingImmediateRef.current;
          if (!pending) return;
          pendingImmediateRef.current = null;
          setEntries((previous) => withLiveAssistant(previous, closeLiveTurn, false));
          launch(pending.text, pending.files, {
            queued: false,
            entry: pending.entry,
            now: true,
          });
        });
        return;
      }
      launch(text, picked, { queued: true });
      return;
    }
    launch(text, picked, { queued: false });
  };

  const stop = () => {
    if (!running) return;
    abortedRef.current = true;
    setQuestionQueue([]);
    void transport.abort();
  };

  const answerApproval = useCallback(
    (allowed: boolean) => {
      const request = approval;
      if (!request || answeredApprovalRef.current === request.requestId) return;
      answeredApprovalRef.current = request.requestId;
      setApprovalQueue((queue) => queue.filter((item) => item.requestId !== request.requestId));
      setFocusSignal((value) => value + 1);
      transport.answerApproval(request.requestId, allowed).catch(() => {
        // The run may have been aborted; nothing else to announce.
      });
    },
    [approval],
  );

  const answerQuestion = useCallback(
    (answers: QuestionAnswer[]) => {
      const request = question;
      if (!request || answeredQuestionRef.current === request.requestId) return;
      answeredQuestionRef.current = request.requestId;
      setQuestionQueue((queue) =>
        queue.filter((item) => item.requestId !== request.requestId),
      );
      setFocusSignal((value) => value + 1);
      transport.answerQuestion(request.requestId, answers).catch(() => {
        // The run may have been aborted; nothing else to announce.
      });
    },
    [question],
  );

  const cancelQuestion = useCallback(() => {
    const request = question;
    if (!request || answeredQuestionRef.current === request.requestId) return;
    answeredQuestionRef.current = request.requestId;
    setQuestionQueue((queue) =>
      queue.filter((item) => item.requestId !== request.requestId),
    );
    setFocusSignal((value) => value + 1);
    transport.cancelQuestion(request.requestId).catch(() => {
      // The run may have been aborted; nothing else to announce.
    });
  }, [question]);

  const saveWorkdir = useCallback(async (next: string) => {
    const saved = await transport.applySettings({ workdir: next });
    setWorkdir(saved.workdir);
  }, []);

  const selectModel = useCallback(
    async (provider: string, model: string) => {
      if (modelBusy) return false;
      setModelBusy(true);
      try {
        const next = await transport.selectModel(provider, model);
        setProviders(next);
        return true;
      } catch {
        return false;
      } finally {
        setModelBusy(false);
      }
    },
    [modelBusy],
  );

  const changeThinking = useCallback(
    async (level: string) => {
      if (thinkingBusy) return false;
      setThinkingBusy(true);
      try {
        const saved = await transport.applySettings({ thinking: level });
        setThinking(saved.thinking);
        return true;
      } catch {
        return false;
      } finally {
        setThinkingBusy(false);
      }
    },
    [thinkingBusy],
  );

  const changePermission = useCallback(
    async (next: Permission) => {
      if (permissionBusy) return false;
      setPermissionBusy(true);
      try {
        const saved = await transport.applySettings({ permission: next });
        setPermission(normalizePermission(saved.permission));
        return true;
      } catch {
        return false;
      } finally {
        setPermissionBusy(false);
      }
    },
    [permissionBusy],
  );

  const handleScroll = () => {
    const node = transcriptRef.current;
    if (!node) return;
    const distance = node.scrollHeight - node.scrollTop - node.clientHeight;
    followRef.current = distance < 140;
    setShowBack(!followRef.current);
  };

  const backToBottom = () => {
    const node = transcriptRef.current;
    if (node) node.scrollTop = node.scrollHeight;
    followRef.current = true;
    setShowBack(false);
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

  return (
    <div className="app">
      <header className="topbar">
        <div className="brand topbar-drag" {...dragRegion}>
          <span className="brand-mark" aria-hidden="true" {...dragRegion} />
          <span className="brand-name" {...dragRegion}>Xgrass</span>
        </div>
        <div className="topbar-actions">
          <button
            type="button"
            className="settings-trigger"
            aria-label="设置"
            title="设置"
            aria-haspopup="dialog"
            aria-expanded={settingsOpen}
            onClick={() => setSettingsOpen(true)}
          >
            <Settings size={15} strokeWidth={1.5} aria-hidden="true" />
          </button>
          {transport.isTauri ? <WindowControls /> : null}
        </div>
      </header>

      <main id="transcript" className="transcript" ref={transcriptRef} onScroll={handleScroll}>
        <div id="messages" className="column" ref={messagesRef}>
          {!loaded ? <div className="loading">正在载入对话…</div> : null}
          {loaded && entries.length === 0 ? (
            <EmptyState onPick={pickSuggestion} />
          ) : null}
          {entries.map((entry) => {
            if (entry.kind === "user") {
              return (
                <UserRow
                  key={entry.id}
                  entry={entry}
                  latest={entry.id === latestUserId}
                />
              );
            }
            if (entry.kind === "reminder") {
              return <ReminderRow key={entry.id} entry={entry} />;
            }
            const live = entry.live && !entry.finalized;
            return (
              <AssistantView
                key={entry.id}
                entry={entry}
                latest={entry.id === latestAssistantId}
                // Settled turns ignore the clock, so the memoized view and its
                // Markdown skip the once-per-second timer re-render entirely.
                now={live ? now : 0}
              />
            );
          })}
        </div>
      </main>

      {showBack ? (
        <div className="back-bottom">
          <button type="button" aria-label="回到底部" onClick={backToBottom}>
            <Icon name="chevron" size={16} />
          </button>
        </div>
      ) : null}

      <Composer
        running={running}
        value={draft}
        files={files}
        workdir={workdir}
        providers={providers}
        modelBusy={modelBusy}
        thinking={thinking}
        thinkingBusy={thinkingBusy}
        permission={permission}
        permissionBusy={permissionBusy}
        busySend={busySend}
        onChange={setDraft}
        onFilesChange={setFiles}
        onSend={submit}
        onStop={stop}
        onWorkdirSave={saveWorkdir}
        onSelectModel={selectModel}
        onThinkingChange={changeThinking}
        onPermissionChange={changePermission}
        focusSignal={focusSignal}
        approval={approval}
        onAnswerApproval={answerApproval}
        question={question}
        onAnswerQuestion={answerQuestion}
        onCancelQuestion={cancelQuestion}
      />

      <SettingsDialog
        open={settingsOpen}
        onOpenChange={setSettingsOpen}
      />
    </div>
  );
}

function WindowControls() {
  const [maximized, setMaximized] = useState(false);

  useEffect(() => {
    const win = getCurrentWindow();
    let disposed = false;
    let unlisten: (() => void) | null = null;

    const sync = () => {
      win
        .isMaximized()
        .then((value) => {
          if (!disposed) setMaximized(value);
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

  return (
    <div className="window-controls">
      <span className="window-controls-rule" aria-hidden="true" />
      <button
        type="button"
        className="window-btn"
        aria-label="最小化"
        title="最小化"
        onClick={() => void win.minimize()}
      >
        <Minus size={14} strokeWidth={1.5} aria-hidden="true" />
      </button>
      <button
        type="button"
        className="window-btn"
        aria-label={maximized ? "还原" : "最大化"}
        title={maximized ? "还原" : "最大化"}
        onClick={() => void win.toggleMaximize()}
      >
        {maximized ? (
          <Minimize2 size={13} strokeWidth={1.5} aria-hidden="true" />
        ) : (
          <Maximize2 size={13} strokeWidth={1.5} aria-hidden="true" />
        )}
      </button>
      <button
        type="button"
        className="window-btn window-btn-close"
        aria-label="关闭"
        title="关闭"
        onClick={() => void win.close()}
      >
        <X size={15} strokeWidth={1.5} aria-hidden="true" />
      </button>
    </div>
  );
}

function EmptyState({ onPick }: { onPick: (text: string) => void }) {
  return (
    <section className="empty">
      <div className="empty-mark" aria-hidden="true" />
      <div className="empty-title">有什么可以帮你？</div>
      <div className="empty-sub">写消息、看文件、跑命令，或者创建一个提醒。</div>
      <div className="suggestions">
        {SUGGESTIONS.map((text) => (
          <button key={text} type="button" className="suggestion" onClick={() => onPick(text)}>
            {text}
          </button>
        ))}
      </div>
    </section>
  );
}
