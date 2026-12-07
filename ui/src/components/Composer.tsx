import { useCallback, useEffect, useRef, useState } from "react";
import { ArrowUp, Maximize2, Mic, Minimize2, Square, X } from "lucide-react";
import type { ProvidersPayload } from "../types";
import { AddMenu } from "./composer/AddMenu";
import { ModelPicker } from "./composer/ModelPicker";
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

function dictationErrorText(error: string | undefined): string {
  switch (error) {
    case "not-allowed":
    case "service-not-allowed":
      return "没有麦克风权限，请在系统设置中允许后重试。";
    case "audio-capture":
      return "没有检测到麦克风。";
    case "network":
      return "语音识别服务不可用，请检查网络。";
    case "no-speech":
      return "";
    default:
      return `语音输入失败${error ? `：${error}` : ""}`;
  }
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
  onChange,
  onFilesChange,
  onSend,
  onStop,
  onWorkdirSave,
  onSelectModel,
  onThinkingChange,
  onToast,
  focusSignal,
}: {
  running: boolean;
  value: string;
  files: File[];
  workdir: string;
  providers: ProvidersPayload | null;
  modelBusy: boolean;
  thinking: string;
  thinkingBusy: boolean;
  onChange: (value: string) => void;
  onFilesChange: (files: File[]) => void;
  onSend: () => void;
  onStop: () => void;
  onWorkdirSave: (workdir: string) => Promise<void>;
  onSelectModel: (provider: string, model: string) => Promise<boolean>;
  onThinkingChange: (thinking: string) => Promise<boolean>;
  onToast: (message: string) => void;
  focusSignal: number;
}) {
  const textarea = useRef<HTMLTextAreaElement>(null);
  const picker = useRef<HTMLInputElement>(null);
  const composing = useRef(false);
  const dictation = useRef<Dictation | null>(null);
  const dictationBase = useRef("");

  const [expanded, setExpanded] = useState(false);
  const [workdirOpen, setWorkdirOpen] = useState(false);
  const [micSupported, setMicSupported] = useState(false);
  const [listening, setListening] = useState(false);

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

  const canSend = Boolean(value.trim()) || files.length > 0;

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
    recorder.onerror = (event) => {
      setListening(false);
      const message = dictationErrorText(event.error);
      if (message) onToast(message);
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
  }, [onChange, onToast, value]);

  const toggleDictation = () => {
    if (!micSupported) {
      onToast("当前环境不支持语音输入。");
      return;
    }
    if (listening) stopDictation();
    else startDictation();
  };

  const changeValue = (next: string) => {
    if (listening) dictationBase.current = next;
    onChange(next);
  };

  const submit = () => {
    if (listening) {
      // Drop any trailing dictation results so they don't refill the cleared draft.
      dictation.current?.abort();
      setListening(false);
    }
    if (!canSend) return;
    onSend();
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

  const sendButton = (
    <button
      type="button"
      id="send-button"
      className={`send-button ${running ? "running" : ""}`}
      aria-label={running ? "停止" : "发送"}
      disabled={!running && !canSend}
      onClick={running ? onStop : submit}
    >
      {running ? (
        <Square size={16} strokeWidth={1.75} fill="currentColor" aria-hidden="true" />
      ) : (
        <ArrowUp size={18} strokeWidth={1.75} aria-hidden="true" />
      )}
    </button>
  );


  return (
    <footer className="composer-wrap">
      <div className={`composer composer-stacked${expanded ? " composer-expanded" : ""}`}>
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

        {files.length > 0 ? (
          <div className="attachment-list" aria-label="待发送附件">
            {files.map((file) => (
              <span className="attachment-chip" key={`${file.name}-${file.size}`}>
                <span className="attachment-name" title={file.name}>
                  {file.name}
                </span>
                <button
                  type="button"
                  className="attachment-remove"
                  aria-label={`移除 ${file.name}`}
                  onClick={() => removeFile(file)}
                >
                  <X size={12} strokeWidth={1.75} aria-hidden="true" />
                </button>
              </span>
            ))}
          </div>
        ) : null}

        <div className="composer-row">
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
                  if (!running) submit();
                }
              }}
            />
          </label>
        </div>

        <div className="composer-toolbar">
          <div className="toolbar-left">
            <AddMenu onAddFiles={pickFiles} />
            <WorkdirChip
              workdir={workdir}
              open={workdirOpen}
              onOpenChange={setWorkdirOpen}
              onSave={onWorkdirSave}
            />
          </div>
          <div className="toolbar-right">
            {modelPicker}
            {micButton}
            {sendButton}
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
