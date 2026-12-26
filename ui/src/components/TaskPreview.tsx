import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { X } from "lucide-react";
import type {
  AssistantEntry,
  ChatEvent,
  Citation,
  Entry,
  PresentedFile,
  QuestionSpec,
  TaskPreviewPayload,
  TodoItem,
  WorkerSummary,
} from "../types";
import {
  applyProcessTurns,
  historyToEntries,
  normalizePreviewTurn,
  workspaceChangesFromRecord,
} from "../history";
import { citationsFromDetails, mergeCitations } from "../citations";
import { useLocale } from "../lib/locale";
import { dialogPortalTarget, useDialogChrome } from "../lib/useDialogChrome";
import {
  TranscriptPreferencesProvider,
  useCodeBlockCollapsedDefault,
  usePresentationPolicy,
} from "../lib/presentation-context";
import { taskStatusKey } from "../lib/taskStatus";
import {
  createPreviewLoader,
  hintToPayload,
  type TaskPreviewHint,
} from "../lib/taskPreview";
import type { ContextUsage } from "../metrics";
import { transport } from "../transport";
import {
  addWorkspaceChanges,
  appendText,
  appendThinking,
  applyContextUsage,
  continueLatestAssistant,
  finishThinking,
  latestAssistantIndex,
  newAssistant,
  startContinuedTurn,
  startTool,
  uid,
  updateTool,
  withLatestAssistant,
} from "../turns";
import { AssistantView } from "./AssistantView";
import { TodoListPanel } from "./TodoListPanel";
import { UserRow } from "./UserRow";

const loadTaskPreview = createPreviewLoader((taskId, view) =>
  transport.taskPreview(taskId, { view }),
);

function summaryFiles(value: unknown): PresentedFile[] {
  if (!Array.isArray(value)) return [];
  return value.flatMap((raw) => {
    if (!raw || typeof raw !== "object") return [];
    const entry = raw as Record<string, unknown>;
    if (typeof entry.path !== "string") return [];
    return [
      {
        path: entry.path,
        description:
          typeof entry.description === "string" ? entry.description : undefined,
      },
    ];
  });
}

function summaryCitations(value: unknown): Citation[] {
  if (!value || typeof value !== "object") return [];
  return citationsFromDetails(value as Record<string, unknown>);
}

function catalogFromEntries(entries: Entry[], extra: Citation[] = []): Citation[] {
  let catalog = extra;
  for (const entry of entries) {
    if (entry.kind !== "assistant" || entry.citations.length === 0) continue;
    catalog = mergeCitations(catalog, entry.citations);
  }
  return catalog;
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
        const raw = step.todos ?? step.details?.todos;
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
  if (status !== "running" && status !== "waiting_user") return entries;
  return withLatestAssistant(entries, (assistant) =>
    assistant.live && !assistant.finalized
      ? assistant
      : { ...assistant, live: true, finalized: false },
  );
}

/**
 * Full task view: sub-agent/class metadata, the task text and a narrow chat
 * transcript of the child session. Opened from a TaskCard; it fetches the
 * child JSONL once and then applies live child events while open.
 */
export function TaskPreview({
  taskId,
  hint,
  onClose,
  onOpenLibrary,
}: {
  taskId: number;
  hint?: TaskPreviewHint;
  onClose: () => void;
  onOpenLibrary?: (taskId: number) => void;
}) {
  const { t } = useLocale();
  useDialogChrome(true);
  const presentationPolicy = usePresentationPolicy();
  const codeBlockCollapsed = useCodeBlockCollapsedDefault();
  const hintRef = useRef(hint);
  hintRef.current = hint;
  const [payload, setPayload] = useState<TaskPreviewPayload | null>(() =>
    hintToPayload(taskId, hint),
  );
  const [full, setFull] = useState(false);
  const fullRef = useRef(false);
  const [entries, setEntries] = useState<Entry[]>([]);
  const [catalog, setCatalog] = useState<Citation[]>([]);
  const [now, setNow] = useState(() => Date.now());
  const [error, setError] = useState("");
  const [retry, setRetry] = useState<{
    attempt: number;
    maxAttempts: number;
  } | null>(null);
  const closeRef = useRef<HTMLButtonElement>(null);
  const restoreRef = useRef<HTMLElement | null>(null);
  const scrollRef = useRef<HTMLDivElement>(null);
  const catalogRef = useRef<Citation[]>([]);
  const onCloseRef = useRef(onClose);
  onCloseRef.current = onClose;

  useEffect(() => {
    restoreRef.current =
      document.activeElement instanceof HTMLElement ? document.activeElement : null;
    closeRef.current?.focus();
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape") {
        event.stopPropagation();
        onCloseRef.current();
      }
    };
    window.addEventListener("keydown", onKeyDown, true);
    return () => {
      window.removeEventListener("keydown", onKeyDown, true);
      restoreRef.current?.focus();
    };
  }, []);

  useEffect(() => {
    const previous = document.body.style.overflow;
    document.body.style.overflow = "hidden";
    return () => {
      document.body.style.overflow = previous;
    };
  }, []);

  useEffect(() => {
    let cancelled = false;
    let unlisten: (() => void) | null = null;
    fullRef.current = false;
    setFull(false);
    setPayload(hintToPayload(taskId, hintRef.current));
    setEntries([]);
    setError("");
    setRetry(null);
    catalogRef.current = [];
    setCatalog([]);
    const rememberCatalog = (incoming: Citation[]) => {
      if (incoming.length === 0) return;
      const merged = mergeCitations(catalogRef.current, incoming);
      if (merged === catalogRef.current) return;
      catalogRef.current = merged;
      setCatalog(merged);
    };
    const apply = (event: ChatEvent) => {
      if (cancelled) return;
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
        const workerSummary: WorkerSummary = {
          title: typeof agent.title === "string" ? agent.title : undefined,
          summary: text,
          files: summaryFiles(agent.files),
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
        setRetry(null);
        const reason =
          typeof event.agent.stopReason === "string" ? event.agent.stopReason : "";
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
          withLatestAssistant(previous, (assistant) => ({
            ...assistant,
            live: false,
            finalized: true,
            stopReason:
              typeof event.agent.stopReason === "string"
                ? event.agent.stopReason
                : "stop",
            durationMs: Math.max(1, Date.now() - assistant.startedAt),
          })),
        );
        return;
      }
      if (event.type !== "subagent") return;
      const agent = event.agent;
      const kind = typeof agent.event === "string" ? agent.event : "";
      if (!kind) return;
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
      if (kind === "message") {
        setPayload((current) =>
          current &&
          (current.task.status === "completed" ||
            current.task.status === "interrupted" ||
            current.task.status === "failed")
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
      if (kind === "waiting-user") {
        const questions = Array.isArray(agent.questions)
          ? (agent.questions as QuestionSpec[])
          : [];
        setPayload((current) =>
          current
            ? {
                ...current,
                task: { ...current.task, status: "waiting_user" },
                pendingQuestion: { requestId: "live", questions },
              }
            : current,
        );
      } else if (kind === "question-answered" || kind === "question-unanswered") {
        setPayload((current) =>
          current
            ? {
                ...current,
                task: { ...current.task, status: "running" },
                pendingQuestion: undefined,
              }
            : current,
        );
      }
      setEntries((previous) => {
        switch (kind) {
          case "message": {
            // A message interrupts the live step: settle the round that was cut
            // off, then show the message as its own user turn so the next turn
            // opens a fresh reply below it.
            const text = typeof agent.text === "string" ? agent.text : "";
            if (!text) return previous;
            const settled = withLatestAssistant(previous, (assistant) =>
              assistant.live
                ? {
                    ...assistant,
                    live: false,
                    finalized: true,
                    stopReason: "aborted",
                    durationMs: Math.max(1, Date.now() - assistant.startedAt),
                  }
                : assistant,
            );
            return [
              ...settled,
              {
                kind: "user",
                id: uid("user"),
                text,
                timestamp: Date.now(),
                attachments: [],
              },
            ];
          }
          case "turn-start":
            return continueLatestAssistant(previous, (assistant) =>
              startContinuedTurn(assistant),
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
            return continueLatestAssistant(previous, (assistant) => {
              const updated = updateTool(assistant, id, (step) => ({
                ...step,
                content: content || step.content,
                isError: Boolean(agent.isError),
                running: false,
                details: details || step.details,
              }));
              if (citations.length === 0) return updated;
              const merged = mergeCitations(updated.citations, citations);
              return merged === updated.citations
                ? updated
                : { ...updated, citations: merged };
            });
          }
          case "context":
            return withLatestAssistant(previous, (assistant) =>
              applyContextUsage(assistant, agent as unknown as ContextUsage),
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
              ...assistant,
              live: false,
              finalized: true,
              stopReason:
                typeof agent.reason === "string" ? agent.reason : "stop",
              durationMs: Math.max(1, Date.now() - assistant.startedAt),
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
      if (incomingFull) {
        fullRef.current = true;
        setFull(true);
      }
      setPayload(data);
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
            data.task.status,
          ),
        ];
        const initialCatalog = catalogFromEntries(
          entries,
          summaryCitations(data.summary),
        );
        if (initialCatalog.length > 0) {
          catalogRef.current = initialCatalog;
          setCatalog(initialCatalog);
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
              files: summaryFiles(data.summary.files),
            },
          });
        }
        setEntries(entries);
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
  }, [taskId]);

  const task = payload?.task;
  const subAgent = payload?.subAgent;
  const klass = payload?.class;
  const status = task?.status ?? "";
  const pendingQuestion = payload?.pendingQuestion;
  const live = entries.some(
    (entry) => entry.kind === "assistant" && entry.live && !entry.finalized,
  );

  const todos = useMemo(() => latestTodos(entries), [entries]);
  const currentTodo = todos.find((item) => item.status === "in_progress") ?? null;
  const latestWorkerSummary = useMemo(() => {
    for (let i = entries.length - 1; i >= 0; i -= 1) {
      const entry = entries[i];
      if (entry.kind === "assistant" && entry.workerSummary) {
        return entry.workerSummary;
      }
    }
    return null;
  }, [entries]);
  const latestFailure = useMemo(() => {
    for (let i = entries.length - 1; i >= 0; i -= 1) {
      const entry = entries[i];
      if (entry.kind === "assistant" && entry.error) return entry.error;
    }
    return null;
  }, [entries]);
  const turnLoads = useRef(new Map<string, Promise<void>>());
  const revealProcess = useCallback(
    async (entry: AssistantEntry) => {
      const seqs = entry.processSeqs ?? [];
      const apply = (turns: Parameters<typeof applyProcessTurns>[1]) => {
        setEntries((previous) =>
          previous.map((item) =>
            item.kind === "assistant" && item.id === entry.id
              ? applyProcessTurns(item, turns)
              : item,
          ),
        );
      };
      if (seqs.length === 0) {
        apply([]);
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
          apply(turns);
        } catch {
          apply([]);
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
    if (!live) return;
    setNow(Date.now());
    const timer = window.setInterval(() => setNow(Date.now()), 1000);
    return () => window.clearInterval(timer);
  }, [live]);

  const taskText = task?.task ?? "";
  const transcript = useMemo(() => {
    if (entries.length === 0) return null;
    const firstUserId = entries.find((entry) => entry.kind === "user")?.id;
    return entries.map((entry) => {
      if (entry.kind === "user") {
        if (entry.id === firstUserId && entry.text.trim() === taskText.trim()) {
          return null;
        }
        return <UserRow key={entry.id} entry={entry} history />;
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
  }, [entries, catalog, now, taskText, revealProcess]);

  const summaryCount = entries.reduce(
    (count, entry) =>
      count + (entry.kind === "assistant" && entry.workerSummary ? 1 : 0),
    0,
  );

  useEffect(() => {
    const node = scrollRef.current;
    if (node) node.scrollTop = node.scrollHeight;
  }, [entries.length, summaryCount, pendingQuestion]);

  return createPortal(
    <div
      className="attachment-preview-overlay"
      onMouseDown={(event) => {
        if (event.target === event.currentTarget) onClose();
      }}
    >
      <div
        className="attachment-preview-card task-preview-card"
        role="dialog"
        aria-modal="true"
        aria-label={t("task.previewTitle", { id: taskId })}
      >
        <header className="attachment-preview-head">
          <span className="attachment-preview-title">
            {t("task.previewTitle", { id: taskId })}
          </span>
          <button
            ref={closeRef}
            type="button"
            className="attachment-preview-close"
            aria-label={t("common.close")}
            title={t("common.close")}
            onClick={onClose}
          >
            <X size={15} strokeWidth={1.9} aria-hidden="true" />
          </button>
        </header>
        <div className="attachment-preview-body task-preview-body" ref={scrollRef}>
          {error ? <div className="attachment-preview-note">{error}</div> : null}
          {payload && task && subAgent && klass ? (
            <>
              <section className="task-preview-meta">
                <div>
                  <span className="task-preview-label">{t("task.id")}</span>
                  <span>#{task.id}</span>
                </div>
                <div>
                  <span className="task-preview-label">{t("task.subAgent")}</span>
                  <span>
                    #{subAgent.id} · {subAgent.name}
                    {subAgent.status ? ` · ${subAgent.status}` : ""}
                  </span>
                </div>
                <div>
                  <span className="task-preview-label">{t("task.class")}</span>
                  <span>
                    #{klass.id} · {klass.name}
                    {klass.description ? ` · ${klass.description}` : ""}
                  </span>
                </div>
                <div>
                  <span className="task-preview-label">{t("task.status")}</span>
                  <span>{status ? t(taskStatusKey(status)) : status}</span>
                </div>
                {task.createdAt ? (
                  <div>
                    <span className="task-preview-label">{t("task.times")}</span>
                    <span>
                      {task.createdAt} → {task.updatedAt}
                    </span>
                  </div>
                ) : null}
              </section>
              <section className="task-preview-task">
                <h4>{t("task.task")}</h4>
                <div className="task-preview-task-text" data-text-interaction-source="">
                  {task.task}
                </div>
              </section>
              {status === "waiting_user" && pendingQuestion ? (
                <div className="task-preview-question task-preview-top-question">
                  <span className="task-preview-question-head">
                    {t("task.waitingUser")}
                  </span>
                  {pendingQuestion.questions.map((question) => (
                    <div key={`top-${question.id}`}>
                      {question.header ? (
                        <strong>{question.header}: </strong>
                      ) : null}
                      {question.question}
                    </div>
                  ))}
                </div>
              ) : null}
              {(status === "running" || status === "retrying") && currentTodo ? (
                <div className="task-preview-current-step">
                  <span className="task-preview-label">
                    {t("task.currentStep")}
                  </span>
                  <span>{currentTodo.content}</span>
                </div>
              ) : null}
              {todos.length > 0 ? <TodoListPanel todos={todos} /> : null}
              {latestWorkerSummary &&
              (status === "completed" ||
                status === "failed" ||
                status === "interrupted" ||
                status === "waiting_user") ? (
                <section className="task-preview-result">
                  <h4>{t("task.result")}</h4>
                  {latestWorkerSummary.title ? (
                    <div className="task-preview-result-title">
                      {latestWorkerSummary.title}
                    </div>
                  ) : null}
                  {latestWorkerSummary.summary ? (
                    <div className="task-preview-task-text">
                      {latestWorkerSummary.summary}
                    </div>
                  ) : null}
                  {latestWorkerSummary.files &&
                  latestWorkerSummary.files.length > 0 ? (
                    <ul className="task-preview-files">
                      {latestWorkerSummary.files.map((file) => (
                        <li key={file.path}>
                          <span>{file.path}</span>
                          {file.description ? (
                            <span className="task-preview-label">
                              {" "}
                              · {file.description}
                            </span>
                          ) : null}
                        </li>
                      ))}
                    </ul>
                  ) : null}
                </section>
              ) : null}
              {onOpenLibrary ? (
                <button
                  type="button"
                  className="task-preview-library-btn"
                  onClick={() => onOpenLibrary(taskId)}
                >
                  {t("task.viewDeliveries")}
                </button>
              ) : null}
              {(status === "failed" || status === "interrupted") &&
              latestFailure ? (
                <section className="task-preview-failure">
                  <span className="task-preview-label">
                    {t("task.failure")}
                  </span>
                  <span>{latestFailure}</span>
                </section>
              ) : null}
            </>
          ) : null}
          <section className="task-preview-chat">
            <h4>{t("task.execution")}</h4>
            <TranscriptPreferencesProvider
              value={{
                transcriptView: presentationPolicy.mode,
                collapseTiming: presentationPolicy.collapseTiming,
                foldedReplies: "final",
                codeBlockCollapsed,
              }}
            >
              <div className="task-preview-transcript">
                {!full && !error ? (
                  <div className="attachment-preview-note">{t("task.loading")}</div>
                ) : full ? (
                  transcript ?? (
                    <div className="attachment-preview-note">
                      {t("task.noTranscript")}
                    </div>
                  )
                ) : null}
                {retry ? (
                  <div className="attachment-preview-note task-preview-retry">
                    {t("task.retryingDetail", {
                      attempt: retry.attempt,
                      max: retry.maxAttempts,
                    })}
                  </div>
                ) : null}
                {pendingQuestion ? (
                  <div className="task-preview-question">
                    <span className="task-preview-question-head">
                      {t("task.waitingUser")}
                    </span>
                    {pendingQuestion.questions.map((question) => (
                      <div key={question.id}>
                        {question.header ? (
                          <strong>{question.header}: </strong>
                        ) : null}
                        {question.question}
                      </div>
                    ))}
                  </div>
                ) : null}
              </div>
            </TranscriptPreferencesProvider>
          </section>
        </div>
      </div>
    </div>,
    dialogPortalTarget(),
  );
}
