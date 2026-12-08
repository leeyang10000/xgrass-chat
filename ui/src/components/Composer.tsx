import { useCallback, useEffect, useRef, useState } from "react";
import { ArrowUp, Maximize2, Mic, Minimize2, Square } from "lucide-react";
import type {
  ApprovalAsk,
  PlanModeState,
  PlanReviewAsk,
  ProvidersPayload,
  QuestionAnswer,
  QuestionAsk,
  SkillInfo,
} from "../types";
import { filterSkills, slashQuery } from "../skills";
import { AddMenu } from "./composer/AddMenu";
import { Attachments } from "./composer/Attachments";
import { DropOverlay } from "./DropOverlay";
import { ModelPicker } from "./composer/ModelPicker";
import { PermissionChip, type Permission } from "./composer/PermissionChip";
import { PlanModeChip } from "./composer/PlanModeChip";
import { PlanReviewCard } from "./composer/PlanReviewCard";
import { QuestionCard } from "./composer/QuestionCard";
import { WorkdirChip } from "./composer/WorkdirChip";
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

export function Composer({
  running,
  value,
  files,
  queue,
  workdir,
  providers,
  modelBusy,
  thinking,
  thinkingBusy,
  permission,
  permissionBusy,
  busySend,
  skills,
  onChange,
  onFilesChange,
  onQueueEdit,
  onQueueRemove,
  onQueueSend,
  onSend,
  onStop,
  onWorkdirSave,
  onSelectModel,
  onThinkingChange,
  onPermissionChange,
  focusSignal,
  approval,
  onAnswerApproval,
  question,
  onAnswerQuestion,
  onCancelQuestion,
  mode,
  modeBusy,
  onModeChange,
  planReview,
  onAnswerPlanReview,
}: {
  running: boolean;
  value: string;
  files: File[];
  queue: QueuedMessage[];
  workdir: string;
  providers: ProvidersPayload | null;
  modelBusy: boolean;
  thinking: string;
  thinkingBusy: boolean;
  permission: Permission;
  permissionBusy: boolean;
  busySend: "queue" | "now";
  skills: SkillInfo[];
  onChange: (value: string) => void;
  onFilesChange: (files: File[]) => void;
  onQueueEdit: (id: string, text: string) => void;
  onQueueRemove: (id: string) => void;
  onQueueSend: (id: string) => void;
  onSend: (alternate?: boolean) => void;
  onStop: () => void;
  onWorkdirSave: (workdir: string) => Promise<void>;
  onSelectModel: (provider: string, model: string) => Promise<boolean>;
  onThinkingChange: (thinking: string) => Promise<boolean>;
  onPermissionChange: (permission: Permission) => Promise<boolean>;
  focusSignal: number;
  approval?: ApprovalAsk | null;
  onAnswerApproval: (allowed: boolean) => void;
  question?: QuestionAsk | null;
  onAnswerQuestion: (answers: QuestionAnswer[]) => void;
  onCancelQuestion: () => void;
  mode: PlanModeState;
  modeBusy?: boolean;
  onModeChange: (active: boolean) => void;
  planReview?: PlanReviewAsk | null;
  onAnswerPlanReview: (approved: boolean, feedback?: string) => void;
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
  const [workdirOpen, setWorkdirOpen] = useState(false);
  const [micSupported, setMicSupported] = useState(false);
  const [listening, setListening] = useState(false);
  const [dragDepth, setDragDepth] = useState(0);
  const [slashIndex, setSlashIndex] = useState(0);
  const [slashClosed, setSlashClosed] = useState(false);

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

  const canSend = Boolean(value.trim()) || files.length > 0;
  const blocked = Boolean(approval) || Boolean(question);
  const dragging = dragDepth > 0;
  blockedRef.current = blocked;

  const query = slashClosed || blocked ? null : slashQuery(value);
  const slashCandidates = query === null ? [] : filterSkills(skills, query);
  const slashOpen = query !== null;
  const activeSlash = Math.min(slashIndex, Math.max(0, slashCandidates.length - 1));

  useEffect(() => {
    setSlashIndex(0);
  }, [query]);

  useEffect(() => {
    setSlashClosed(false);
  }, [value]);

  const chooseSkill = (skill: SkillInfo) => {
    onChange(`/${skill.name} `);
    setSlashClosed(false);
    setSlashIndex(0);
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
    onSend(alternate);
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

  const micButton = (
    <button
      type="button"
      className={`composer-icon-button${listening ? " mic-listening" : ""}`}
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
      <Mic size={17} strokeWidth={1.75} aria-hidden="true" />
    </button>
  );

  // While a run is active the button sends (using the busy preference) when
  // there is something to send, and stops when the draft is empty.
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
      disabled={!running && !canSend}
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
            <div className="slash-menu-head">{t("composer.skills")}</div>
            {slashCandidates.length === 0 ? (
              <div className="slash-empty">
                {skills.length === 0
                  ? t("composer.skillEmpty")
                  : t("composer.skillNoMatch")}
              </div>
            ) : (
              slashCandidates.map((skill, index) => (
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
              ))
            )}
          </div>
        ) : null}

        {files.length > 0 && !blocked ? (
          <Attachments files={files} onRemove={removeFile} />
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
              <textarea
                ref={textarea}
                id="input"
                rows={1}
                value={value}
                placeholder={t("composer.placeholder")}
                autoComplete="off"
                spellCheck={false}
                onChange={(event) => changeValue(event.target.value)}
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
                onKeyDown={(event) => {
                  if (slashOpen && slashCandidates.length > 0) {
                    if (event.key === "ArrowDown") {
                      event.preventDefault();
                      setSlashIndex((index) => (index + 1) % slashCandidates.length);
                      return;
                    }
                    if (event.key === "ArrowUp") {
                      event.preventDefault();
                      setSlashIndex(
                        (index) =>
                          (index - 1 + slashCandidates.length) %
                          slashCandidates.length,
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
                    slashCandidates.length > 0
                  ) {
                    event.preventDefault();
                    chooseSkill(slashCandidates[activeSlash]);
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
            <AddMenu
              onAddFiles={pickFiles}
              onEditWorkdir={() => setWorkdirOpen(true)}
              extra={
                <WorkdirChip
                  workdir={workdir}
                  open={workdirOpen}
                  onOpenChange={setWorkdirOpen}
                  onSave={onWorkdirSave}
                  chip={false}
                />
              }
            />
            <PlanModeChip mode={mode} busy={modeBusy} onChange={onModeChange} />
            <PermissionChip
              value={permission}
              busy={permissionBusy}
              onChange={onPermissionChange}
            />
          </div>
          <div className="toolbar-right">
            {modelPicker}
            {micButton}
            {approval || question ? null : sendButton}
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
