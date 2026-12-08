import { useCallback, useEffect, useRef, useState } from "react";
import type { DragEvent as ReactDragEvent } from "react";
import { ArrowUp, Maximize2, Mic, Minimize2, Square } from "lucide-react";
import type {
  ApprovalAsk,
  ProvidersPayload,
  QuestionAnswer,
  QuestionAsk,
} from "../types";
import { AddMenu } from "./composer/AddMenu";
import { Attachments } from "./composer/Attachments";
import { ModelPicker } from "./composer/ModelPicker";
import { PermissionChip, type Permission } from "./composer/PermissionChip";
import { QuestionCard } from "./composer/QuestionCard";
import { WorkdirChip } from "./composer/WorkdirChip";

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
  workdir,
  providers,
  modelBusy,
  thinking,
  thinkingBusy,
  permission,
  permissionBusy,
  busySend,
  onChange,
  onFilesChange,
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
}: {
  running: boolean;
  value: string;
  files: File[];
  workdir: string;
  providers: ProvidersPayload | null;
  modelBusy: boolean;
  thinking: string;
  thinkingBusy: boolean;
  permission: Permission;
  permissionBusy: boolean;
  busySend: "queue" | "now";
  onChange: (value: string) => void;
  onFilesChange: (files: File[]) => void;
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
}) {
  const textarea = useRef<HTMLTextAreaElement>(null);
  const approvalCard = useRef<HTMLDivElement>(null);
  const picker = useRef<HTMLInputElement>(null);
  const composing = useRef(false);
  const dictation = useRef<Dictation | null>(null);
  const dictationBase = useRef("");

  const [expanded, setExpanded] = useState(false);
  const [workdirOpen, setWorkdirOpen] = useState(false);
  const [micSupported, setMicSupported] = useState(false);
  const [listening, setListening] = useState(false);
  const [dragDepth, setDragDepth] = useState(0);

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

  // Keep files dropped outside the composer from opening in the browser. The
  // card's own drop handler still runs first because React listens at the root.
  useEffect(() => {
    const hasFiles = (event: DragEvent) =>
      Array.from(event.dataTransfer?.types ?? []).includes("Files");
    const allow = (event: DragEvent) => {
      if (!hasFiles(event)) return;
      event.preventDefault();
    };
    const settle = (event: DragEvent) => {
      if (!hasFiles(event)) return;
      event.preventDefault();
      setDragDepth(0);
    };
    window.addEventListener("dragover", allow);
    window.addEventListener("drop", settle);
    return () => {
      window.removeEventListener("dragover", allow);
      window.removeEventListener("drop", settle);
    };
  }, []);

  const canSend = Boolean(value.trim()) || files.length > 0;
  const blocked = Boolean(approval) || Boolean(question);
  const dragging = dragDepth > 0 && !running && !blocked;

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

  const removeFile = (target: File) => {
    onFilesChange(
      files.filter(
        (file) => !(file.name === target.name && file.size === target.size),
      ),
    );
  };

  const pickFiles = () => picker.current?.click();

  const dragHasFiles = (event: ReactDragEvent) =>
    Array.from(event.dataTransfer?.types ?? []).includes("Files");

  const handleDragEnter = (event: ReactDragEvent) => {
    if (!dragHasFiles(event) || running || blocked) return;
    event.preventDefault();
    setDragDepth((depth) => depth + 1);
  };

  const handleDragOver = (event: ReactDragEvent) => {
    if (!dragHasFiles(event)) return;
    event.preventDefault();
    event.dataTransfer.dropEffect = running || blocked ? "none" : "copy";
  };

  const handleDragLeave = (event: ReactDragEvent) => {
    if (!dragHasFiles(event)) return;
    setDragDepth((depth) => Math.max(0, depth - 1));
  };

  const handleDrop = (event: ReactDragEvent) => {
    if (!dragHasFiles(event)) return;
    event.preventDefault();
    setDragDepth(0);
    if (running || blocked) return;
    addFiles(event.dataTransfer.files);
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

  const micButton = (
    <button
      type="button"
      className={`composer-icon-button${listening ? " mic-listening" : ""}`}
      aria-label={listening ? "停止听写" : "语音输入"}
      title={
        micSupported ? (listening ? "停止听写" : "语音输入") : "当前环境不支持语音输入"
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
      ? "立即发送（停止当前运行）"
      : "排队发送"
    : "发送";
  const sendButton = (
    <button
      type="button"
      id="send-button"
      className={`send-button ${showStop ? "running" : ""}`}
      aria-label={showStop ? "停止" : "发送"}
      title={showStop ? "停止" : sendTitle}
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
      <div
        className={`composer composer-stacked${expanded ? " composer-expanded" : ""}`}
        data-dragging={dragging ? "true" : undefined}
        onDragEnter={handleDragEnter}
        onDragOver={handleDragOver}
        onDragLeave={handleDragLeave}
        onDrop={handleDrop}
      >
        <button
          type="button"
          className="composer-icon-button composer-expand"
          aria-label={expanded ? "收起编辑区" : "展开编辑区"}
          title={expanded ? "收起编辑区" : "展开编辑区"}
          onClick={() => setExpanded((value) => !value)}
        >
          {expanded ? (
            <Minimize2 size={15} strokeWidth={1.75} aria-hidden="true" />
          ) : (
            <Maximize2 size={15} strokeWidth={1.75} aria-hidden="true" />
          )}
        </button>

        {files.length > 0 && !blocked ? (
          <Attachments files={files} onRemove={removeFile} />
        ) : null}
        {dragging ? <div className="composer-drop-hint">松开以添加文件</div> : null}

        <div className="composer-row">
          {approval ? (
            <div
              ref={approvalCard}
              className="approval-card"
              role="alertdialog"
              aria-modal="true"
              aria-label="等待审批"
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
                <span className="approval-badge">等待审批</span>
                <span className="approval-tool">{approval.toolName}</span>
              </div>
              <div className="approval-meta">
                <span className="approval-permission">
                  请求权限 <code>{approval.permissions}</code>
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
                  拒绝
                </button>
                <button
                  type="button"
                  className="approval-allow"
                  onClick={() => onAnswerApproval(true)}
                >
                  允许一次
                </button>
              </div>
            </div>
          ) : question ? (
            <QuestionCard
              ask={question}
              onAnswer={onAnswerQuestion}
              onCancel={onCancelQuestion}
            />
          ) : (
            <label className="input-wrap">
              <span className="sr-only">消息</span>
              <textarea
                ref={textarea}
                id="input"
                rows={1}
                value={value}
                placeholder="有什么可以帮忙的…"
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

      <div className="composer-note">Xgrass 可能会出错，请核查重要信息。</div>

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
