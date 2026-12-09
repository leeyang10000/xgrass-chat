import { useCallback, useEffect, useRef, useState } from "react";
import {
  ArrowUp,
  FileText,
  Folder,
  ListTodo,
  Maximize2,
  Mic,
  Minimize2,
  Square,
  X,
} from "lucide-react";
import type {
  ApprovalAsk,
  PlanReviewAsk,
  ProvidersPayload,
  QuestionAnswer,
  QuestionAsk,
  SkillInfo,
  WorkspaceEntry,
  WorkspaceMention,
} from "../types";
import {
  filterBuiltinCommands,
  filterSkills,
  slashQuery,
  type BuiltinSlashCommand,
} from "../skills";
import { mentionQuery, stripMentionQuery } from "../mentions";
import { AddMenu } from "./composer/AddMenu";
import { Attachments } from "./composer/Attachments";
import { DropOverlay } from "./DropOverlay";
import { MentionMenu } from "./composer/MentionMenu";
import { ModelPicker } from "./composer/ModelPicker";
import { PlanReviewCard } from "./composer/PlanReviewCard";
import { QuestionCard } from "./composer/QuestionCard";
import { QueuePanel, type QueuedMessage } from "./QueuePanel";
import { useLocale } from "../lib/locale";
import { transport } from "../transport";

/** Best-effort MIME type for files read from a Tauri drop. */
const MIME_BY_EXTENSION: Record<string, string> = {
  png: "image/png",
  jpg: "image/jpeg",
  jpeg: "image/jpeg",
  gif: "image/gif",
  webp: "image/webp",
  bmp: "image/bmp",
  svg: "image/svg+xml",
  avif: "image/avif",
  pdf: "application/pdf",
  txt: "text/plain",
  md: "text/markdown",
  json: "application/json",
  csv: "text/csv",
};

function mimeForName(name: string): string {
  const index = name.lastIndexOf(".");
  if (index <= 0) return "application/octet-stream";
  return MIME_BY_EXTENSION[name.slice(index + 1).toLowerCase()] ?? "application/octet-stream";
}

/** Read one OS-dropped path through the Tauri shell into a web File. */
async function fileFromPath(path: string): Promise<File | null> {
  try {
    const payload = await transport.readLocalFile(path);
    const binary = atob(payload.data);
    const bytes = new Uint8Array(binary.length);
    for (let index = 0; index < binary.length; index += 1) {
      bytes[index] = binary.charCodeAt(index);
    }
    return new File([bytes], payload.name, { type: mimeForName(payload.name) });
  } catch {
    return null;
  }
}

type DictationResult = {
  isFinal: boolean;
  0?: { transcript: string };
};

type DictationEvent = {
  resultIndex: number;
  results: ArrayLike<DictationResult>;
};

type DictationErrorEvent = {
  error?: string;
};

type Dictation = {
  lang: string;
  continuous: boolean;
  interimResults: boolean;
  maxAlternatives: number;
  onstart: (() => void) | null;
  onresult: ((event: DictationEvent) => void) | null;
  onerror: ((event: DictationErrorEvent) => void) | null;
  onend: (() => void) | null;
  start: () => void;
  stop: () => void;
  abort: () => void;
};

type DictationConstructor = new () => Dictation;

function dictationConstructor(): DictationConstructor | null {
  if (typeof window === "undefined") return null;
  const scope = window as unknown as {
    SpeechRecognition?: DictationConstructor;
    webkitSpeechRecognition?: DictationConstructor;
  };
  return scope.SpeechRecognition ?? scope.webkitSpeechRecognition ?? null;
}

/** Join dictated text to what is already written, spacing Latin words only. */
function appendDictation(base: string, text: string): string {
  if (!base) return text;
  if (!text) return base;
  if (/\s$/.test(base)) return base + text;
  if (/[A-Za-z0-9]$/.test(base) && /^[A-Za-z0-9]/.test(text)) return `${base} ${text}`;
  return base + text;
}

/** Last path segment, for the chip label; the full path stays in `title`. */
function baseName(path: string): string {
  const parts = path.replace(/[\\/]+$/, "").split(/[\\/]/).filter(Boolean);
  return parts[parts.length - 1] ?? path;
}

export function Composer({
  running,
  value,
  files,
  mentions,
  queue,
  providers,
  modelBusy,
  thinking,
  thinkingBusy,
  busySend,
  skills,
  onChange,
  onFilesChange,
  onMentionsChange,
  onQueueEdit,
  onQueueRemove,
  onQueueSend,
  onSend,
  onStop,
  onSelectModel,
  onThinkingChange,
  focusSignal,
  approval,
  onAnswerApproval,
  question,
  onAnswerQuestion,
  onCancelQuestion,
  planReview,
  onAnswerPlanReview,
  planActive,
  onExitPlan,
}: {
  running: boolean;
  value: string;
  files: File[];
  mentions: WorkspaceMention[];
  queue: QueuedMessage[];
  providers: ProvidersPayload | null;
  modelBusy: boolean;
  thinking: string;
  thinkingBusy: boolean;
  busySend: "queue" | "now";
  skills: SkillInfo[];
  onChange: (value: string) => void;
  onFilesChange: (files: File[]) => void;
  onMentionsChange: (mentions: WorkspaceMention[]) => void;
  onQueueEdit: (id: string, text: string) => void;
  onQueueRemove: (id: string) => void;
  onQueueSend: (id: string) => void;
  /** `command` overrides the visible draft, used by the /计划 chip. */
  onSend: (alternate?: boolean, command?: string) => void;
  onStop: () => void;
  onSelectModel: (provider: string, model: string) => Promise<boolean>;
  onThinkingChange: (thinking: string | null) => Promise<boolean>;
  focusSignal: number;
  approval?: ApprovalAsk | null;
  onAnswerApproval: (allowed: boolean) => void;
  question?: QuestionAsk | null;
  onAnswerQuestion: (answers: QuestionAnswer[]) => void;
  onCancelQuestion: () => void;
  planReview?: PlanReviewAsk | null;
  onAnswerPlanReview: (approved: boolean, feedback?: string) => void;
  /** The backend Plan mode is on, so the composer shows its plan chip. */
  planActive: boolean;
  /** Leave Plan mode from the chip's hover ×. */
  onExitPlan: () => void;
}) {
  const { t } = useLocale();
  const textarea = useRef<HTMLTextAreaElement>(null);
  const approvalCard = useRef<HTMLDivElement>(null);
  const picker = useRef<HTMLInputElement>(null);
  const composing = useRef(false);
  const dictation = useRef<Dictation | null>(null);
  const dictationBase = useRef("");
  const addFilesRef = useRef<(selected: FileList | File[] | null) => void>(() => {});
  const blockedRef = useRef(false);
  // The HTML5 drop handler runs first; the native Tauri fallback skips a drop it
  // already saw so the same files are never added twice.
  const htmlDropAtRef = useRef(0);

  const [expanded, setExpanded] = useState(false);
  const [planCommand, setPlanCommand] = useState(false);
  const [micSupported, setMicSupported] = useState(false);
  const [listening, setListening] = useState(false);
  const [dragDepth, setDragDepth] = useState(0);
  const [slashIndex, setSlashIndex] = useState(0);
  const [slashClosed, setSlashClosed] = useState(false);
  const [caret, setCaret] = useState(0);
  const [mentionClosed, setMentionClosed] = useState(false);
  const [mentionIndex, setMentionIndex] = useState(0);
  const [mentionItems, setMentionItems] = useState<WorkspaceEntry[]>([]);

  useEffect(() => {
    setMicSupported(Boolean(dictationConstructor()));
    return () => {
      dictation.current?.abort();
      dictation.current = null;
    };
  }, []);

  useEffect(() => {
    const node = textarea.current;
    if (!node) return;
    node.style.height = "auto";
    const limit = expanded ? Math.round(window.innerHeight * 0.42) : 190;
    // Expanding must be visible even when the draft is shorter than the box.
    const floor = expanded ? Math.round(window.innerHeight * 0.26) : 0;
    node.style.height = `${Math.min(Math.max(node.scrollHeight, floor), limit)}px`;
  }, [value, expanded]);

  useEffect(() => {
    if (focusSignal > 0) textarea.current?.focus({ preventScroll: true });
  }, [focusSignal]);

  useEffect(() => {
    if (approval) approvalCard.current?.focus({ preventScroll: true });
  }, [approval?.requestId]);

  // Page-wide drag tracking: the full-viewport overlay is only a display, so
  // these window listeners own the enter/leave count and keep a drop from
  // opening in the browser. The composer's own drop handler still adds files.
  useEffect(() => {
    const hasFiles = (event: DragEvent) =>
      Array.from(event.dataTransfer?.types ?? []).includes("Files");
    const onDragEnter = (event: DragEvent) => {
      if (!hasFiles(event)) return;
      event.preventDefault();
      setDragDepth((depth) => depth + 1);
    };
    const onDragOver = (event: DragEvent) => {
      if (!hasFiles(event)) return;
      event.preventDefault();
      if (event.dataTransfer) {
        event.dataTransfer.dropEffect = blockedRef.current ? "none" : "copy";
      }
    };
    const onDragLeave = (event: DragEvent) => {
      if (!hasFiles(event)) return;
      // `relatedTarget === null` means the pointer left the window entirely.
      if (!event.relatedTarget) {
        setDragDepth(0);
        return;
      }
      const leftViewport =
        event.clientX <= 0 ||
        event.clientY <= 0 ||
        event.clientX >= window.innerWidth ||
        event.clientY >= window.innerHeight;
      if (
        (event.target === document.documentElement || event.target === document.body) &&
        leftViewport
      ) {
        setDragDepth(0);
        return;
      }
      setDragDepth((depth) => Math.max(0, depth - 1));
    };
    const onDrop = (event: DragEvent) => {
      if (!hasFiles(event)) return;
      event.preventDefault();
      setDragDepth(0);
      htmlDropAtRef.current = Date.now();
      if (blockedRef.current) return;
      const dropped = Array.from(event.dataTransfer?.files ?? []);
      if (dropped.length > 0) addFilesRef.current(dropped);
    };
    const onDragEnd = () => setDragDepth(0);
    window.addEventListener("dragenter", onDragEnter);
    window.addEventListener("dragover", onDragOver);
    window.addEventListener("dragleave", onDragLeave);
    window.addEventListener("drop", onDrop);
    window.addEventListener("dragend", onDragEnd);
    return () => {
      window.removeEventListener("dragenter", onDragEnter);
      window.removeEventListener("dragover", onDragOver);
      window.removeEventListener("dragleave", onDragLeave);
      window.removeEventListener("drop", onDrop);
      window.removeEventListener("dragend", onDragEnd);
    };
  }, []);

  // The desktop shell uses Tauri's native drag-drop handler: WebView2 cannot
  // expose OS-dropped files through HTML5 `dataTransfer`, so the native events
  // carry absolute paths instead. Both paths share the same overlay counter.
  useEffect(() => {
    if (!transport.isTauri) return;
    let disposed = false;
    let unlisten: (() => void) | null = null;
    void import("@tauri-apps/api/webview")
      .then(({ getCurrentWebview }) =>
        getCurrentWebview().onDragDropEvent((event) => {
          const payload = event.payload;
          if (payload.type === "enter" || payload.type === "over") {
            setDragDepth(1);
            return;
          }
          if (payload.type === "leave") {
            setDragDepth(0);
            return;
          }
          if (payload.type !== "drop") return;
          setDragDepth(0);
          if (Date.now() - htmlDropAtRef.current < 1000) return;
          if (blockedRef.current) return;
          void Promise.all(payload.paths.map((path) => fileFromPath(path)))
            .then((picked) => {
              addFilesRef.current(picked.filter((file): file is File => file !== null));
            })
            .catch(() => {
              // A path that disappears mid-drop is simply skipped.
            });
        }),
      )
      .then((fn) => {
        if (disposed) fn();
        else unlisten = fn;
      })
      .catch(() => {
        // The browser preview has no webview drag events.
      });
    return () => {
      disposed = true;
      unlisten?.();
    };
  }, []);

  const canSend =
    planCommand || Boolean(value.trim()) || files.length > 0 || mentions.length > 0;
  const blocked = Boolean(approval) || Boolean(question);
  const dragging = dragDepth > 0;
  blockedRef.current = blocked;

  const activeMention = blocked
    ? null
    : mentionClosed
      ? null
      : mentionQuery(value, caret);
  const mentionOpen = activeMention !== null;
  const mentionNeedle = activeMention?.query ?? null;

  const query =
    slashClosed || blocked || mentionOpen || planCommand ? null : slashQuery(value);
  const builtinCandidates =
    query === null ? [] : filterBuiltinCommands(query);
  const slashCandidates = query === null ? [] : filterSkills(skills, query);
  const slashOpen = query !== null;
  const slashTotal = builtinCandidates.length + slashCandidates.length;
  const activeSlash = Math.min(slashIndex, Math.max(0, slashTotal - 1));
  const activeMentionIndex = Math.min(
    mentionIndex,
    Math.max(0, mentionItems.length - 1),
  );

  useEffect(() => {
    setSlashIndex(0);
  }, [query]);

  useEffect(() => {
    setSlashClosed(false);
    setMentionClosed(false);
  }, [value]);

  useEffect(() => {
    setMentionIndex(0);
  }, [mentionNeedle]);

  useEffect(() => {
    if (mentionNeedle === null) {
      setMentionItems([]);
      return;
    }
    let cancelled = false;
    const timer = window.setTimeout(() => {
      transport
        .workspaceEntries(mentionNeedle, 50)
        .then((entries) => {
          if (!cancelled) setMentionItems(entries);
        })
        .catch(() => {
          if (!cancelled) setMentionItems([]);
        });
    }, 120);
    return () => {
      cancelled = true;
      window.clearTimeout(timer);
    };
  }, [mentionNeedle]);

  const chooseSkill = (skill: SkillInfo) => {
    onChange(`/${skill.name} `);
    setSlashClosed(false);
    setSlashIndex(0);
    setCaret(skill.name.length + 2);
    requestAnimationFrame(() => textarea.current?.focus({ preventScroll: true }));
  };

  const chooseBuiltin = (command: BuiltinSlashCommand) => {
    if (command.name === "plan") {
      // Picking /plan enters the plan chip instead of typing a command; the
      // textarea then edits only the task description.
      setPlanCommand(true);
      onChange("");
      setCaret(0);
    } else {
      onChange(`/${command.name} `);
      setCaret(command.name.length + 2);
    }
    setSlashClosed(false);
    setSlashIndex(0);
    requestAnimationFrame(() => textarea.current?.focus({ preventScroll: true }));
  };

  const chooseMention = (entry: WorkspaceEntry) => {
    if (!activeMention) return;
    const stripped = stripMentionQuery(value, activeMention);
    const mention: WorkspaceMention = { path: entry.path, kind: entry.kind };
    onChange(stripped.text);
    onMentionsChange([
      ...mentions.filter(
        (item) => item.path !== mention.path || item.kind !== mention.kind,
      ),
      mention,
    ]);
    setMentionItems([]);
    setMentionIndex(0);
    setCaret(stripped.caret);
    requestAnimationFrame(() => {
      textarea.current?.setSelectionRange(stripped.caret, stripped.caret);
      textarea.current?.focus({ preventScroll: true });
    });
  };

  const removeMention = (mention: WorkspaceMention) => {
    onMentionsChange(
      mentions.filter(
        (item) => item.path !== mention.path || item.kind !== mention.kind,
      ),
    );
    requestAnimationFrame(() => textarea.current?.focus({ preventScroll: true }));
  };

  const stopDictation = useCallback(() => {
    dictation.current?.stop();
    setListening(false);
  }, []);

  const startDictation = useCallback(() => {
    const Recognition = dictationConstructor();
    if (!Recognition) return;
    let recorder = dictation.current;
    if (!recorder) {
      recorder = new Recognition();
      dictation.current = recorder;
    }
    recorder.lang = "zh-CN";
    recorder.continuous = true;
    recorder.interimResults = true;
    recorder.maxAlternatives = 1;
    dictationBase.current = value;

    recorder.onstart = () => setListening(true);
    recorder.onend = () => setListening(false);
    recorder.onerror = () => {
      setListening(false);
    };
    recorder.onresult = (event) => {
      let interim = "";
      for (let index = event.resultIndex; index < event.results.length; index += 1) {
        const result = event.results[index];
        const text = result?.[0]?.transcript ?? "";
        if (result?.isFinal) {
          dictationBase.current = appendDictation(dictationBase.current, text);
        } else {
          interim += text;
        }
      }
      onChange(appendDictation(dictationBase.current, interim));
    };

    try {
      recorder.start();
      setListening(true);
    } catch {
      // start() throws when a previous session is still shutting down.
      setListening(false);
    }
  }, [onChange, value]);

  const toggleDictation = () => {
    if (!micSupported) return;
    if (listening) stopDictation();
    else startDictation();
  };

  const changeValue = (next: string) => {
    if (listening) dictationBase.current = next;
    onChange(next);
  };

  const submit = (alternate = false) => {
    if (listening) {
      // Drop any trailing dictation results so they don't refill the cleared draft.
      dictation.current?.abort();
      setListening(false);
    }
    if (!canSend) return;
    // The chip is a gesture: it sends `/plan <description>` through the same
    // parseModeCommand path as a typed command, or just `/plan` when empty.
    // While Plan is already active the next message is a revision note, so it
    // goes through the same path and keeps the bubble's plan chip.
    const body = value.trim();
    const command =
      planCommand || (planActive && body)
        ? `/plan${body ? ` ${body}` : ""}`
        : undefined;
    setPlanCommand(false);
    onSend(alternate, command);
  };

  const addFiles = (selected: FileList | File[] | null) => {
    if (!selected) return;
    const list = selected instanceof FileList ? Array.from(selected) : selected;
    if (list.length === 0) return;
    const next = [...files];
    for (const file of list) {
      // The same file picked twice should only appear once.
      if (!next.some((value) => value.name === file.name && value.size === file.size)) {
        next.push(file);
      }
    }
    onFilesChange(next);
  };
  addFilesRef.current = addFiles;

  const removeFile = (target: File) => {
    onFilesChange(
      files.filter(
        (file) => !(file.name === target.name && file.size === target.size),
      ),
    );
  };

  const pickFiles = () => picker.current?.click();

  const startPlan = () => {
    setPlanCommand(true);
    setSlashClosed(true);
    setMentionClosed(true);
    requestAnimationFrame(() => textarea.current?.focus({ preventScroll: true }));
  };

  const removePlan = () => {
    setPlanCommand(false);
    requestAnimationFrame(() => textarea.current?.focus({ preventScroll: true }));
  };

  const modelPicker = (
    <ModelPicker
      providers={providers}
      thinking={thinking}
      busy={modelBusy}
      thinkingBusy={thinkingBusy}
      onSelect={onSelectModel}
      onThinking={onThinkingChange}
    />
  );

  // The idle mic occupies the primary send seat; while a run is active it
  // demotes to a secondary outlined button beside send/stop.
  const micPrimary = !running && !canSend;
  const micClass = listening
    ? "composer-mic mic-listening"
    : micPrimary
      ? "send-button composer-mic"
      : "composer-icon-button composer-mic mic-secondary";
  const micButton = (
    <button
      type="button"
      className={micClass}
      aria-label={listening ? t("composer.dictationStop") : t("composer.dictationStart")}
      title={
        micSupported
          ? listening
            ? t("composer.dictationStop")
            : t("composer.dictationStart")
          : t("composer.dictationUnsupported")
      }
      aria-pressed={listening}
      disabled={!micSupported}
      onClick={toggleDictation}
    >
      <Mic
        size={listening || micPrimary ? 18 : 16}
        strokeWidth={1.75}
        aria-hidden="true"
      />
    </button>
  );

  // Idle empty: mic. Idle with a draft: send replaces mic.
  // Running empty: mic stays and send becomes stop. Running with a draft:
  // mic stays and the filled button is send (queue / send now).
  const showStop = running && !canSend;
  const sendTitle = running
    ? busySend === "now"
      ? t("composer.sendNow")
      : t("composer.queue")
    : t("composer.send");
  const sendButton = (
    <button
      type="button"
      id="send-button"
      className={`send-button ${showStop ? "running" : ""}`}
      aria-label={showStop ? t("composer.stop") : t("composer.send")}
      title={showStop ? t("composer.stop") : sendTitle}
      onClick={showStop ? onStop : () => submit(false)}
    >
      {showStop ? (
        <Square size={16} strokeWidth={1.75} fill="currentColor" aria-hidden="true" />
      ) : (
        <ArrowUp size={18} strokeWidth={1.75} aria-hidden="true" />
      )}
    </button>
  );


  return (
    <footer className="composer-wrap">
      {dragging ? <DropOverlay disabled={blocked} /> : null}
      {queue.length > 0 ? (
        <QueuePanel
          messages={queue}
          onEdit={onQueueEdit}
          onRemove={onQueueRemove}
          onSend={onQueueSend}
        />
      ) : null}
      <div
        className={`composer composer-stacked${expanded ? " composer-expanded" : ""}`}
        data-dragging={dragging ? "true" : undefined}
      >
        <button
          type="button"
          className="composer-icon-button composer-expand"
          aria-label={expanded ? t("composer.collapse") : t("composer.expand")}
          title={expanded ? t("composer.collapse") : t("composer.expand")}
          onClick={() => setExpanded((value) => !value)}
        >
          {expanded ? (
            <Minimize2 size={15} strokeWidth={1.75} aria-hidden="true" />
          ) : (
            <Maximize2 size={15} strokeWidth={1.75} aria-hidden="true" />
          )}
        </button>

        {slashOpen ? (
          <div
            className="slash-menu"
            role="listbox"
            aria-label={t("composer.skillMenu")}
          >
            {slashTotal === 0 ? (
              <div className="slash-empty">
                {skills.length === 0
                  ? t("composer.skillEmpty")
                  : t("composer.skillNoMatch")}
              </div>
            ) : (
              <>
                {builtinCandidates.length > 0 ? (
                  <>
                    <div className="slash-menu-head">
                      {t("composer.builtinCommands")}
                    </div>
                    {builtinCandidates.map((command, index) => (
                      <button
                        key={`builtin:${command.name}`}
                        type="button"
                        role="option"
                        aria-selected={index === activeSlash}
                        className={`slash-item${index === activeSlash ? " slash-item-active" : ""}`}
                        onMouseDown={(event) => event.preventDefault()}
                        onClick={() => chooseBuiltin(command)}
                      >
                        <span className="slash-name">/{command.name}</span>
                        <span className="slash-desc">{t(command.descriptionKey)}</span>
                      </button>
                    ))}
                  </>
                ) : null}
                {slashCandidates.length > 0 ? (
                  <>
                    <div className="slash-menu-head">{t("composer.skills")}</div>
                    {slashCandidates.map((skill, offset) => {
                      const index = builtinCandidates.length + offset;
                      return (
                        <button
                          key={skill.name}
                          type="button"
                          role="option"
                          aria-selected={index === activeSlash}
                          className={`slash-item${index === activeSlash ? " slash-item-active" : ""}`}
                          onMouseDown={(event) => event.preventDefault()}
                          onClick={() => chooseSkill(skill)}
                        >
                          <span className="slash-name">/{skill.name}</span>
                          <span className="slash-desc">
                            {skill.description}
                            {skill.disableModelInvocation ? (
                              <span className="slash-badge">
                                {t("composer.skillUserOnly")}
                              </span>
                            ) : null}
                          </span>
                        </button>
                      );
                    })}
                  </>
                ) : null}
              </>
            )}
          </div>
        ) : null}

        {mentionOpen ? (
          <MentionMenu
            items={mentionItems}
            activeIndex={activeMentionIndex}
            onPick={chooseMention}
          />
        ) : null}

        <div className="composer-row">
          {approval ? (
            <div
              ref={approvalCard}
              className="approval-card"
              role="alertdialog"
              aria-modal="true"
              aria-label={t("approval.waiting")}
              tabIndex={0}
              onKeyDown={(event) => {
                if (event.key === "Enter") {
                  if (event.target !== approvalCard.current) return;
                  event.preventDefault();
                  onAnswerApproval(true);
                } else if (event.key === "Escape") {
                  event.preventDefault();
                  onAnswerApproval(false);
                }
              }}
            >
              <div className="approval-head">
                <span className="approval-badge">{t("approval.waiting")}</span>
                <span className="approval-tool">{approval.toolName}</span>
              </div>
              <div className="approval-meta">
                <span className="approval-permission">
                  {t("approval.requestPermission", { permissions: approval.permissions })}
                </span>
                {approval.justification ? (
                  <span className="approval-reason">{approval.justification}</span>
                ) : null}
              </div>
              {approval.command ? (
                <pre className="approval-command">{approval.command}</pre>
              ) : null}
              <div className="approval-actions">
                <button
                  type="button"
                  className="approval-deny"
                  onClick={() => onAnswerApproval(false)}
                >
                  {t("approval.deny")}
                </button>
                <button
                  type="button"
                  className="approval-allow"
                  onClick={() => onAnswerApproval(true)}
                >
                  {t("approval.allowOnce")}
                </button>
              </div>
            </div>
          ) : planReview ? (
            <PlanReviewCard ask={planReview} onAnswer={onAnswerPlanReview} />
          ) : question ? (
            <QuestionCard
              ask={question}
              onAnswer={onAnswerQuestion}
              onCancel={onCancelQuestion}
            />
          ) : (
            <label className="input-wrap">
              <span className="sr-only">{t("composer.message")}</span>
              {(planCommand && !planActive) || files.length > 0 || mentions.length > 0 ? (
                <span className="input-chips">
                  {planCommand && !planActive ? (
                    <button
                      type="button"
                      className="composer-chip composer-chip-plan"
                      title={t("composer.planRemove")}
                      aria-label={t("composer.planRemove")}
                      onClick={removePlan}
                    >
                      <ListTodo size={12} strokeWidth={1.9} aria-hidden="true" />
                      <span className="composer-chip-name">{t("composer.planChip")}</span>
                    </button>
                  ) : null}
                  <Attachments files={files} onRemove={removeFile} />
                  {mentions.map((mention) => (
                    <span
                      key={`${mention.kind}:${mention.path}`}
                      className="composer-chip"
                      title={mention.path}
                    >
                      {mention.kind === "dir" ? (
                        <Folder size={12} strokeWidth={1.75} aria-hidden="true" />
                      ) : (
                        <FileText size={12} strokeWidth={1.75} aria-hidden="true" />
                      )}
                      <span className="composer-chip-name">
                        {baseName(mention.path)}
                      </span>
                      <button
                        type="button"
                        className="composer-chip-remove"
                        aria-label={t("composer.removeReference", { path: mention.path })}
                        title={t("common.remove")}
                        onClick={() => removeMention(mention)}
                      >
                        <X size={11} strokeWidth={2.2} aria-hidden="true" />
                      </button>
                    </span>
                  ))}
                </span>
              ) : null}
              <textarea
                ref={textarea}
                id="input"
                rows={1}
                value={value}
                placeholder={
                  planCommand || planActive
                    ? t("composer.planPlaceholder")
                    : t("composer.placeholder")
                }
                autoComplete="off"
                spellCheck={false}
                onChange={(event) => {
                  changeValue(event.target.value);
                  setCaret(event.target.selectionStart ?? 0);
                }}
                onPaste={(event) => {
                  const pasted = Array.from(event.clipboardData.items)
                    .filter((item) => item.kind === "file")
                    .map((item) => item.getAsFile())
                    .filter((file): file is File => file !== null);
                  if (pasted.length > 0) {
                    event.preventDefault();
                    addFiles(pasted);
                  }
                }}
                onCompositionStart={() => {
                  composing.current = true;
                }}
                onCompositionEnd={() => {
                  composing.current = false;
                }}
                onSelect={(event) =>
                  setCaret(event.currentTarget.selectionStart ?? 0)
                }
                onClick={(event) =>
                  setCaret(event.currentTarget.selectionStart ?? 0)
                }
                onKeyDown={(event) => {
                  if (
                    event.key === "Backspace" &&
                    !composing.current &&
                    !event.metaKey &&
                    !event.ctrlKey &&
                    !event.altKey
                  ) {
                    const node = event.currentTarget;
                    // Chips live outside the draft, so Backspace at the very
                    // start removes the last chip instead of one character.
                    if (
                      node.selectionStart === node.selectionEnd &&
                      node.selectionStart === 0
                    ) {
                      if (planCommand && !value.trim()) {
                        event.preventDefault();
                        removePlan();
                        return;
                      }
                      if (mentions.length > 0) {
                        event.preventDefault();
                        removeMention(mentions[mentions.length - 1]);
                        return;
                      }
                      if (files.length > 0) {
                        event.preventDefault();
                        removeFile(files[files.length - 1]);
                        return;
                      }
                    }
                  }
                  if (mentionOpen) {
                    if (event.key === "ArrowDown" && mentionItems.length > 0) {
                      event.preventDefault();
                      setMentionIndex(
                        (index) => (index + 1) % mentionItems.length,
                      );
                      return;
                    }
                    if (event.key === "ArrowUp" && mentionItems.length > 0) {
                      event.preventDefault();
                      setMentionIndex(
                        (index) =>
                          (index - 1 + mentionItems.length) %
                          mentionItems.length,
                      );
                      return;
                    }
                    if (event.key === "Escape") {
                      event.preventDefault();
                      setMentionClosed(true);
                      return;
                    }
                    if (
                      (event.key === "Enter" || event.key === "Tab") &&
                      !event.shiftKey &&
                      !composing.current &&
                      mentionItems.length > 0
                    ) {
                      event.preventDefault();
                      chooseMention(mentionItems[activeMentionIndex]);
                      return;
                    }
                  }

                  if (slashOpen && slashTotal > 0) {
                    if (event.key === "ArrowDown") {
                      event.preventDefault();
                      setSlashIndex((index) => (index + 1) % slashTotal);
                      return;
                    }
                    if (event.key === "ArrowUp") {
                      event.preventDefault();
                      setSlashIndex(
                        (index) => (index - 1 + slashTotal) % slashTotal,
                      );
                      return;
                    }
                  }
                  if (slashOpen && event.key === "Escape") {
                    event.preventDefault();
                    setSlashClosed(true);
                    return;
                  }
                  if (
                    slashOpen &&
                    event.key === "Enter" &&
                    !event.shiftKey &&
                    !event.metaKey &&
                    !event.ctrlKey &&
                    !composing.current &&
                    slashTotal > 0
                  ) {
                    event.preventDefault();
                    if (activeSlash < builtinCandidates.length) {
                      const command = builtinCandidates[activeSlash];
                      // Typing the exact command and pressing Enter runs it
                      // instead of inserting a trailing space first.
                      if (value.trim().toLowerCase() === `/${command.name}`) {
                        submit(false);
                      } else {
                        chooseBuiltin(command);
                      }
                      return;
                    }
                    const skill =
                      slashCandidates[activeSlash - builtinCandidates.length];
                    if (skill) chooseSkill(skill);
                    return;
                  }
                  if (event.key === "Enter" && !event.shiftKey && !composing.current) {
                    event.preventDefault();
                    submit(event.metaKey || event.ctrlKey);
                  }
                }}
              />
            </label>
          )}
        </div>

        <div className="composer-toolbar">
          <div className="toolbar-left">
            <AddMenu onAddFiles={pickFiles} onAddPlan={startPlan} />
            {planActive ? (
              <span className="composer-chip composer-chip-plan composer-plan-mode">
                <button
                  type="button"
                  className="composer-chip-remove plan-mode-close"
                  aria-label={t("plan.exit")}
                  title={t("plan.exit")}
                  onClick={onExitPlan}
                >
                  <X size={11} strokeWidth={2.2} aria-hidden="true" />
                </button>
                <ListTodo size={12} strokeWidth={1.9} aria-hidden="true" />
                <span className="composer-chip-name">{t("plan.modeChip")}</span>
              </span>
            ) : null}
            {modelPicker}
          </div>
          <div className="toolbar-right">
            {approval || question ? null : (
              <>
                {!canSend || running ? micButton : null}
                {canSend || running ? sendButton : null}
              </>
            )}
          </div>
        </div>
      </div>

      <div className="composer-note">
        {queue.length > 0
          ? running
            ? t("queue.interjectHint")
            : t("queue.resumeHint")
          : t("composer.note")}
      </div>

      <input
        ref={picker}
        type="file"
        multiple
        className="sr-only"
        tabIndex={-1}
        aria-hidden="true"
        onChange={(event) => {
          addFiles(event.target.files);
          // Allow picking the same file again later.
          event.target.value = "";
        }}
      />
    </footer>
  );
}
