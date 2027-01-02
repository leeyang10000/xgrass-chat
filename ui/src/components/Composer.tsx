import { useCallback, useEffect, useLayoutEffect, useRef, useState } from "react";
import {
  ArrowUp,
  AudioLines,
  CircleX,
  FileText,
  Folder,
  ListTodo,
  Square,
  X,
} from "lucide-react";
import type {
  ApprovalAsk,
  PlanReviewAsk,
  QuestionAnswer,
  QuestionAsk,
  SkillInfo,
  SessionStats,
  TodoItem,
  WorkspaceEntry,
  WorkspaceMention,
} from "../types";
import type { LiveStreamState } from "../session-stats";
import {
  filterBuiltinCommands,
  filterSkills,
  isComposerCommand,
  slashQuery,
  stripSlashToken,
  type BuiltinSlashCommand,
} from "../skills";
import { mentionQuery, stripMentionQuery } from "../mentions";
import { isImageFile, isStreamMediaFile, isStreamMediaName, mimeForExtension } from "../preview";
import { AddMenu } from "./composer/AddMenu";
import { Attachments } from "./composer/Attachments";
import { DropOverlay } from "./DropOverlay";
import { MentionMenu } from "./composer/MentionMenu";
import { QuotePreview } from "./QuotePreview";
import { ApprovalCard, ApprovalPendingEntry, type ApprovalPending } from "./ApprovalCard";
import { PlanReviewCard } from "./composer/PlanReviewCard";
import { QuestionCard } from "./composer/QuestionCard";
import { QueuePanel, type QueuedMessage } from "./QueuePanel";
import { TodoListPanel } from "./TodoListPanel";
import { ComposerStats } from "./ComposerStats";
import {
  cssPointFromPhysical,
  droppedFileErrorKey,
  droppedFileErrorKind,
  droppedFileName,
  fileDropAccepts,
  fileDropShowsOverlay,
  html5DropAttachesFiles,
  liveDropRects,
  TAURI_DROP_MAX_LABEL,
} from "../lib/fileDrop";
import { useLocale } from "../lib/locale";
import { toast } from "../lib/toast";
import {
  fileFromLocalPath,
  localFileSize,
  markLocalFile,
  osFilePath,
} from "../lib/localAttachment";
import {
  ASR_LISTEN_ARM_MS,
  ASR_MAX_SECONDS,
  ASR_STREAM_MS,
  commitDictationUtterances,
  composerActionSeats,
  dictationFailureReason,
  isDictationMicDenied,
  isDictationNeedModel,
  mergeDictationPartial,
} from "../lib/asr";
import { transport } from "../transport";
import { stopTts } from "../lib/ttsPlayer";
import { VOICE_OFF, preferredAsrCatalogId } from "../lib/voiceCatalog";
import { withVoiceEnsure } from "../lib/voiceEnsure";
import type { Translator } from "../locale/translate";

/** Read one OS-dropped path through the Tauri shell into a web File. */
async function fileFromPath(path: string): Promise<File> {
  const name = droppedFileName(path);
  if (isStreamMediaName(name)) {
    const stat = await transport.statLocalFile(path);
    if (!stat.size) {
      throw new Error("File is empty");
    }
    const mime = mimeForExtension(stat.name || name) || "application/octet-stream";
    return fileFromLocalPath(path, stat.name || name, stat.size, mime);
  }
  const payload = await transport.readLocalFile(path);
  const binary = atob(payload.data);
  const bytes = new Uint8Array(binary.length);
  for (let index = 0; index < binary.length; index += 1) {
    bytes[index] = binary.charCodeAt(index);
  }
  return new File([bytes], payload.name, {
    type: mimeForExtension(payload.name) || "application/octet-stream",
  });
}

function toastDroppedFileError(t: Translator, path: string, error: unknown) {
  const name = droppedFileName(path);
  toast.error(
    t(droppedFileErrorKey(droppedFileErrorKind(error)), {
      name,
      size: TAURI_DROP_MAX_LABEL,
    }),
  );
}

/** Last path segment, for the chip label; the full path stays in `title`. */
function baseName(path: string): string {
  const parts = path.replace(/[\\/]+$/, "").split(/[\\/]/).filter(Boolean);
  return parts[parts.length - 1] ?? path;
}

function cssPointFromTauri(position: {
  x: number;
  y: number;
  toLogical?: (scale: number) => { x: number; y: number };
}): { x: number; y: number } {
  const scale = window.devicePixelRatio || 1;
  if (typeof position.toLogical === "function") {
    return position.toLogical(scale);
  }
  return cssPointFromPhysical(position, scale);
}

export function Composer({
  running,
  value,
  files,
  mentions,
  quotes,
  queue,
  todos,
  busySend,
  skills,
  stats,
  live,
  onChange,
  onFilesChange,
  onMentionsChange,
  onQuotesChange,
  onQueueEdit,
  onQueueRemove,
  onQueueSend,
  onSend,
  onStop,
  focusSignal,
  approval,
  pendingApproval = null,
  onAnswerApproval,
  planReview,
  onAnswerPlanReview,
  question,
  onAnswerQuestion,
  onCancelQuestion,
  planActive,
  onEnterPlan,
  onExitPlan,
  autoAsrSend = false,
  inputId = "input",
  sendButtonId = "send-button",
  placeholder,
  enableSkills = false,
  scope = "chat",
}: {
  running: boolean;
  value: string;
  files: File[];
  mentions: WorkspaceMention[];
  quotes: string[];
  queue: QueuedMessage[];
  /** Worker checklist shown above the composer in a task popup. */
  todos?: TodoItem[];
  busySend: "queue" | "now";
  skills: SkillInfo[];
  stats: SessionStats;
  live?: LiveStreamState;
  onChange: (value: string) => void;
  onFilesChange: (files: File[]) => void;
  onMentionsChange: (mentions: WorkspaceMention[]) => void;
  onQuotesChange: (quotes: string[]) => void;
  onQueueEdit: (id: string, text: string) => void;
  onQueueRemove: (id: string) => void;
  onQueueSend: (id: string) => void;
  /** `command` overrides the visible draft, used to wrap a Plan-mode message. */
  onSend: (alternate?: boolean, command?: string) => void;
  onStop: () => void;
  focusSignal: number;
  approval?: ApprovalAsk | null;
  /** Entry that opens the owning surface; never a second ApprovalCard. */
  pendingApproval?: ApprovalPending | null;
  onAnswerApproval: (allowed: boolean, always?: boolean) => void;
  planReview?: PlanReviewAsk | null;
  onAnswerPlanReview: (approved: boolean, feedback?: string) => void;
  question?: QuestionAsk | null;
  onAnswerQuestion: (answers: QuestionAnswer[]) => void;
  onCancelQuestion: () => void;
  /** The backend Plan mode is on, so the composer shows its plan chip. */
  planActive: boolean;
  /** Enter Plan mode immediately, from the + menu or the /plan command. */
  onEnterPlan: () => void;
  /** Leave Plan mode by clicking the toolbar chip. */
  onExitPlan: () => void;
  /** Send the transcript when voice input stops. */
  autoAsrSend?: boolean;
  /** Input / send button ids so a portal composer never duplicates `#input`. */
  inputId?: string;
  sendButtonId?: string;
  /** Optional task-popup placeholder; defaults to the main chat copy. */
  placeholder?: string;
  /** Whether the slash menu lists the supplied skill catalog. */
  enableSkills?: boolean;
  /** `task` keeps drops scoped inside `.task-preview-card`; `chat` ignores them while it is open. */
  scope?: "chat" | "task";
}) {
  const { t } = useLocale();
  const textarea = useRef<HTMLTextAreaElement>(null);
  const picker = useRef<HTMLInputElement>(null);
  const composing = useRef(false);
  const capturing = useRef(false);
  const ensuring = useRef(false);
  const captureGen = useRef(0);
  const armedAt = useRef(0);
  const maxTimer = useRef(0);
  const pollTimer = useRef(0);
  const polling = useRef(false);
  const heardDictation = useRef(false);
  const dictationTail = useRef("");
  const addFilesRef = useRef<(selected: FileList | File[] | null) => void>(() => {});
  const blockedRef = useRef(false);
  // The HTML5 drop handler runs first; the native Tauri fallback skips a drop it
  // already saw so the same files are never added twice.
  const htmlDropAtRef = useRef(0);

  const [listening, setListening] = useState(false);
  const [transcribing, setTranscribing] = useState(false);
  const [dropHover, setDropHover] = useState(false);
  const [slashIndex, setSlashIndex] = useState(0);
  const [slashClosed, setSlashClosed] = useState(false);
  const [caret, setCaret] = useState(0);
  const [mentionClosed, setMentionClosed] = useState(false);
  const [mentionIndex, setMentionIndex] = useState(0);
  const [mentionItems, setMentionItems] = useState<WorkspaceEntry[]>([]);

  useEffect(() => {
    return () => {
      captureGen.current += 1;
      capturing.current = false;
      if (maxTimer.current) {
        window.clearTimeout(maxTimer.current);
        maxTimer.current = 0;
      }
      if (pollTimer.current) {
        window.clearInterval(pollTimer.current);
        pollTimer.current = 0;
      }
      void transport.dictationCancel();
    };
  }, []);

  // Set the height before paint so a keystroke never collapses and regrows the
  // box, which would flash the thumbnail row sharing the composer's wrap.
  useLayoutEffect(() => {
    const node = textarea.current;
    if (!node) return;
    node.style.height = "auto";
    const styles = getComputedStyle(node);
    const line = parseFloat(styles.lineHeight) || 26;
    const pad =
      (parseFloat(styles.paddingTop) || 0) +
      (parseFloat(styles.paddingBottom) || 0);
    const maxLines =
      parseFloat(styles.getPropertyValue("--composer-max-lines")) || 8;
    const limit = line * maxLines + pad;
    node.style.height = `${Math.min(node.scrollHeight, limit)}px`;
  }, [value]);

  useEffect(() => {
    if (focusSignal > 0) textarea.current?.focus({ preventScroll: true });
  }, [focusSignal]);

  // Window listeners keep the browser from navigating on drop. Overlay
  // visibility follows the pointer's CSS position, not enter/leave depth:
  // WebView2 often sends `relatedTarget === null` mid-drag, and iframe app
  // panes swallow HTML5 events. Tauri native events use physical pixels.
  useEffect(() => {
    const hasFiles = (event: DragEvent) =>
      Array.from(event.dataTransfer?.types ?? []).includes("Files");
    const syncHover = (x: number, y: number) => {
      setDropHover(fileDropShowsOverlay(scope, x, y, liveDropRects()));
    };
    const onDragEnter = (event: DragEvent) => {
      if (!hasFiles(event)) return;
      event.preventDefault();
      syncHover(event.clientX, event.clientY);
    };
    const onDragOver = (event: DragEvent) => {
      if (!hasFiles(event)) return;
      event.preventDefault();
      const rects = liveDropRects();
      const show = fileDropShowsOverlay(scope, event.clientX, event.clientY, rects);
      setDropHover(show);
      if (event.dataTransfer) {
        event.dataTransfer.dropEffect =
          !fileDropAccepts(scope, event.clientX, event.clientY, rects) ||
          blockedRef.current
            ? "none"
            : "copy";
      }
    };
    const onDragLeave = (event: DragEvent) => {
      if (!hasFiles(event)) return;
      const leftViewport =
        event.clientX <= 0 ||
        event.clientY <= 0 ||
        event.clientX >= window.innerWidth ||
        event.clientY >= window.innerHeight;
      if (leftViewport) {
        setDropHover(false);
        return;
      }
      syncHover(event.clientX, event.clientY);
    };
    const onDrop = (event: DragEvent) => {
      if (!hasFiles(event)) return;
      event.preventDefault();
      setDropHover(false);
      if (blockedRef.current) return;
      if (!fileDropAccepts(scope, event.clientX, event.clientY, liveDropRects())) {
        return;
      }
      // WebView2 FileList is empty/0-byte for many OS drops (video). Native
      // Tauri paths are the source of truth; do not stamp htmlDropAtRef.
      if (!html5DropAttachesFiles(transport.isTauri)) return;
      const dropped = Array.from(event.dataTransfer?.files ?? []);
      if (dropped.length === 0) {
        toast.error(t("composer.dropEmpty"));
        return;
      }
      htmlDropAtRef.current = Date.now();
      addFilesRef.current(dropped);
    };
    const onDragEnd = () => setDropHover(false);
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
  }, [scope, t]);

  // The desktop shell uses Tauri's native drag-drop handler: WebView2 cannot
  // expose OS-dropped files through HTML5 `dataTransfer`, so the native events
  // carry absolute paths instead. Both paths share the same overlay flag.
  useEffect(() => {
    if (!transport.isTauri) return;
    let disposed = false;
    let unlisten: (() => void) | null = null;
    void import("@tauri-apps/api/webview")
      .then(({ getCurrentWebview }) =>
        getCurrentWebview().onDragDropEvent((event) => {
          const payload = event.payload;
          if (payload.type === "leave") {
            setDropHover(false);
            return;
          }
          const point = cssPointFromTauri(payload.position);
          const rects = liveDropRects();
          if (payload.type === "enter" || payload.type === "over") {
            setDropHover(fileDropShowsOverlay(scope, point.x, point.y, rects));
            return;
          }
          if (payload.type !== "drop") return;
          setDropHover(false);
          if (Date.now() - htmlDropAtRef.current < 1000) return;
          if (!fileDropAccepts(scope, point.x, point.y, rects)) return;
          if (blockedRef.current) return;
          void Promise.allSettled(payload.paths.map((path) => fileFromPath(path))).then(
            (results) => {
              const picked: File[] = [];
              results.forEach((result, index) => {
                if (result.status === "fulfilled") {
                  picked.push(result.value);
                  return;
                }
                toastDroppedFileError(t, payload.paths[index] ?? "", result.reason);
              });
              if (picked.length > 0) addFilesRef.current(picked);
            },
          );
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
  }, [scope, t]);

  const canSend =
    Boolean(value.trim()) ||
    files.length > 0 ||
    mentions.length > 0 ||
    quotes.length > 0;
  // A sandbox approval or the question overlay replaces the input row.
  const blocked = Boolean(approval || question);
  const dragging = dropHover;
  blockedRef.current = blocked;

  const activeMention = blocked
    ? null
    : mentionClosed
      ? null
      : mentionQuery(value, caret);
  const mentionOpen = activeMention !== null;
  const mentionNeedle = activeMention?.query ?? null;

  const query =
    slashClosed || blocked || mentionOpen ? null : slashQuery(value);
  const builtinCandidates =
    query === null ? [] : filterBuiltinCommands(query);
  // The lead has no skill tool; `/name` is ordinary text, so only worker
  // composers enable the caller-supplied skill catalog in the slash menu.
  const slashCandidates: SkillInfo[] =
    enableSkills && query !== null ? filterSkills(skills, query) : [];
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
    // Picking a skill sends it immediately; it takes no arguments.
    setSlashClosed(false);
    setSlashIndex(0);
    setCaret(0);
    onChange("");
    onSend(false, `/${skill.name}`);
  };

  const chooseBuiltin = (command: BuiltinSlashCommand) => {
    setSlashClosed(false);
    setSlashIndex(0);
    if (command.name === "compact") {
      // /compact takes no argument and runs now, exactly like typing it.
      setCaret(0);
      onChange("");
      onSend(false, "/compact");
      return;
    }
    // Keep any task text after the command token; picking /plan from
    // `/plan 改一下…` must not throw the description away.
    const rest = stripSlashToken(value);
    if (command.name === "plan") {
      if (!planActive) onEnterPlan();
    } else if (planActive) {
      onExitPlan();
    }
    onChange(rest);
    setCaret(rest.length);
    requestAnimationFrame(() => {
      textarea.current?.setSelectionRange(rest.length, rest.length);
      textarea.current?.focus({ preventScroll: true });
    });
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

  const removeQuote = (index: number) => {
    onQuotesChange(quotes.filter((_, at) => at !== index));
    requestAnimationFrame(() => textarea.current?.focus({ preventScroll: true }));
  };

  const clearMaxTimer = useCallback(() => {
    if (maxTimer.current) {
      window.clearTimeout(maxTimer.current);
      maxTimer.current = 0;
    }
    if (pollTimer.current) {
      window.clearInterval(pollTimer.current);
      pollTimer.current = 0;
    }
  }, []);

  const failDictation = useCallback(
    (error: unknown) => {
      capturing.current = false;
      dictationTail.current = "";
      clearMaxTimer();
      setListening(false);
      setTranscribing(false);
      void transport.dictationCancel();
      const reason = dictationFailureReason(error);
      toast.error(
        isDictationMicDenied(reason)
          ? t("composer.dictationMicDenied")
          : isDictationNeedModel(reason)
            ? t("composer.dictationNeedModel")
            : /empty recording/i.test(reason)
              ? t("composer.dictationFailed")
              : t("composer.dictationError", { reason }),
      );
    },
    [clearMaxTimer, t],
  );

  const applyStream = useCallback(
    (result: {
      utterances?: string[];
      partial?: string | null;
      speaking?: boolean;
    }) => {
      const current = textarea.current?.value ?? "";
      const utterances = (result.utterances || []).map((item) => item.trim()).filter(Boolean);
      let next = current;
      let tail = dictationTail.current;
      if (utterances.length) {
        const committed = commitDictationUtterances(next, tail, utterances);
        next = committed.value;
        tail = committed.tail;
        heardDictation.current = true;
      }
      if (typeof result.partial === "string") {
        const merged = mergeDictationPartial(next, tail, result.partial);
        next = merged.value;
        tail = merged.tail;
        if (merged.tail) heardDictation.current = true;
      }
      dictationTail.current = tail;
      if (next !== current) onChange(next);
      return next;
    },
    [onChange],
  );

  const pollDictation = useCallback(
    async (gen: number) => {
      if (polling.current || gen !== captureGen.current) return;
      polling.current = true;
      try {
        const clip = await transport.dictationTake();
        if (gen !== captureGen.current) return;
        if (!clip?.pcmBase64) return;
        const result = await transport.asrStream({
          pcmBase64: clip.pcmBase64,
          sampleRate: clip.sampleRate,
          language: "auto",
        });
        if (gen !== captureGen.current) return;
        applyStream(result);
      } catch (error) {
        if (gen !== captureGen.current) return;
        failDictation(error);
      } finally {
        polling.current = false;
      }
    },
    [applyStream, failDictation],
  );

  const finishDictation = useCallback(async () => {
    capturing.current = false;
    clearMaxTimer();
    setListening(false);
    setTranscribing(true);
    const waitStart = Date.now();
    while (polling.current && Date.now() - waitStart < 5000) {
      await new Promise((resolve) => window.setTimeout(resolve, 20));
    }
    const gen = ++captureGen.current;
    try {
      const clip = await transport.dictationStop();
      if (gen !== captureGen.current) return;
      const result = await transport.asrStream({
        pcmBase64: clip?.pcmBase64,
        sampleRate: clip?.sampleRate,
        language: "auto",
        flush: true,
      });
      if (gen !== captureGen.current) return;
      const next = applyStream({ ...result, partial: result.partial ?? "" });
      if (!heardDictation.current) {
        toast.error(t("composer.dictationFailed"));
      } else if (autoAsrSend) {
        const body = next.trim();
        if (body) {
          const command =
            planActive && !isComposerCommand(body) ? `/plan ${body}` : body;
          onSend(false, command);
        }
      }
    } catch (error) {
      if (gen !== captureGen.current) return;
      const reason = dictationFailureReason(error);
      if (/no dictation session/i.test(reason)) return;
      failDictation(error);
    } finally {
      if (gen === captureGen.current) {
        dictationTail.current = "";
        setTranscribing(false);
      }
    }
  }, [applyStream, autoAsrSend, clearMaxTimer, failDictation, onSend, planActive, t]);

  const startDictation = useCallback(async () => {
    if (capturing.current || ensuring.current) return;
    if (!transport.capabilities().nativeDictation) {
      toast.error(t("composer.dictationUnsupported"));
      return;
    }
    stopTts();
    const gen = ++captureGen.current;
    ensuring.current = true;
    heardDictation.current = false;
    dictationTail.current = "";
    armedAt.current = Date.now();
    try {
      const catalogId = preferredAsrCatalogId();
      if (catalogId === VOICE_OFF) {
        const status = await transport.asrStatus();
        if (gen !== captureGen.current) {
          void transport.dictationCancel();
          return;
        }
        if (status.loaded !== true && status.ready !== true) {
          toast.error(t("composer.dictationNeedModel"));
          return;
        }
      } else {
        const ensured = await withVoiceEnsure(
          () => transport.asrEnsure({ catalogId }),
          {
            preparing: t("composer.dictationPreparing"),
            ready: t("composer.dictationReady"),
          },
          () => transport.asrStatus(),
        );
        if (gen !== captureGen.current) {
          void transport.dictationCancel();
          return;
        }
        if (ensured.prepared) return;
      }
      ensuring.current = false;
      capturing.current = true;
      setListening(true);
      await transport.dictationStart();
      if (gen !== captureGen.current) {
        capturing.current = false;
        setListening(false);
        void transport.dictationCancel();
        return;
      }
      await transport.asrStream({ reset: true, language: "auto" });
      if (gen !== captureGen.current) {
        capturing.current = false;
        setListening(false);
        void transport.dictationCancel();
        return;
      }
      maxTimer.current = window.setTimeout(() => {
        void finishDictation();
      }, ASR_MAX_SECONDS * 1000);
      pollTimer.current = window.setInterval(() => {
        void pollDictation(gen);
      }, ASR_STREAM_MS);
    } catch (error) {
      if (gen === captureGen.current) failDictation(error);
    } finally {
      ensuring.current = false;
    }
  }, [failDictation, finishDictation, pollDictation, t]);

  const toggleDictation = () => {
    if (transcribing || ensuring.current) return;
    if (capturing.current || listening) {
      if (Date.now() - armedAt.current < ASR_LISTEN_ARM_MS) return;
      void finishDictation();
      return;
    }
    stopTts();
    void startDictation();
  };

  const changeValue = (next: string) => {
    onChange(next);
  };

  const submit = (alternate = false) => {
    if (listening || capturing.current || transcribing) {
      toggleDictation();
      return;
    }
    if (!canSend) return;
    // While Plan is active the message goes through the same `/plan <body>`
    // command path as a typed command, so the bubble keeps its plan chip. A
    // slash gesture already carries its own mode switch and must not be
    // wrapped again (`/plan /agent` would send `/agent` as a user message).
    const body = value.trim();
    const command =
      planActive && body && !isComposerCommand(body) ? `/plan ${body}` : undefined;
    onSend(alternate, command);
  };

  const addFiles = (selected: FileList | File[] | null) => {
    if (!selected) return;
    const list = selected instanceof FileList ? Array.from(selected) : selected;
    if (list.length === 0) return;
    const next = [...files];
    for (const file of list) {
      if (isStreamMediaFile(file)) {
        const path = osFilePath(file);
        if (!path) {
          toast.error(t("composer.dropNeedsPath", { name: file.name }));
          continue;
        }
        markLocalFile(file, path, file.size || localFileSize(file));
      }
      const size = localFileSize(file);
      // The same file picked twice should only appear once.
      if (!next.some((value) => value.name === file.name && localFileSize(value) === size)) {
        next.push(file);
      }
    }
    onFilesChange(next);
  };
  addFilesRef.current = addFiles;

  const removeFile = (target: File) => {
    onFilesChange(
      files.filter(
        (file) =>
          !(file.name === target.name && localFileSize(file) === localFileSize(target)),
      ),
    );
    requestAnimationFrame(() => textarea.current?.focus({ preventScroll: true }));
  };

  /** Chips sit before the draft. Backspace at caret 0 pops the rightmost one.
   * Image thumbs stay until their overlay close is clicked. */
  const removeChipBeforeCaret = () => {
    if (mentions.length > 0) {
      removeMention(mentions[mentions.length - 1]);
      return true;
    }
    const documents = files.filter((file) => !isImageFile(file));
    if (documents.length > 0) {
      removeFile(documents[documents.length - 1]);
      return true;
    }
    if (quotes.length > 0) {
      removeQuote(quotes.length - 1);
      return true;
    }
    return false;
  };

  const pickFiles = () => {
    if (!transport.isTauri) {
      picker.current?.click();
      return;
    }
    void transport.pickLocalFiles().then((paths) => {
      if (paths.length === 0) return;
      void Promise.allSettled(paths.map((path) => fileFromPath(path))).then((results) => {
        const picked: File[] = [];
        results.forEach((result, index) => {
          if (result.status === "fulfilled") {
            picked.push(result.value);
            return;
          }
          toastDroppedFileError(t, paths[index] ?? "", result.reason);
        });
        if (picked.length > 0) addFilesRef.current(picked);
      });
    });
  };

  const startPlan = () => {
    onEnterPlan();
    setSlashClosed(true);
    setMentionClosed(true);
    requestAnimationFrame(() => textarea.current?.focus({ preventScroll: true }));
  };

  const planChip = (
    <button
      type="button"
      className="composer-chip composer-chip-plan composer-plan-chip"
      aria-label={t("plan.exit")}
      title={t("plan.exit")}
      onClick={onExitPlan}
    >
      <span className="composer-plan-glyph" aria-hidden="true">
        <ListTodo
          className="composer-plan-rest"
          size={14}
          strokeWidth={1.9}
        />
        <CircleX className="composer-plan-close" size={14} strokeWidth={2} />
      </span>
      <span className="composer-chip-name">{t("plan.modeChip")}</span>
    </button>
  );

  // The model seat moved to Settings; the composer only keeps the plan chip.
  // The idle mic occupies the primary send seat; while a run is active it
  // demotes to a secondary outlined button beside send/stop. Dictation keeps
  // the stop control in that seat even after transcript text arrives.
  const { dictating, showMic, showSend, micPrimary } = composerActionSeats({
    listening,
    transcribing,
    running,
    canSend,
  });
  const micClass = [
    micPrimary ? "send-button composer-mic" : "composer-icon-button composer-mic mic-secondary",
    dictating ? "mic-listening" : "",
  ]
    .filter(Boolean)
    .join(" ");
  const micLabel = transcribing
    ? t("composer.dictationTranscribing")
    : listening
      ? t("composer.dictationStop")
      : t("composer.dictationStart");
  const micButton = (
    <button
      type="button"
      className={micClass}
      aria-label={micLabel}
      title={micLabel}
      disabled={transcribing}
      onPointerDown={(event) => {
        if (event.button !== 0) return;
        event.preventDefault();
        toggleDictation();
      }}
      onKeyDown={(event) => {
        if (event.key !== " " && event.key !== "Enter") return;
        event.preventDefault();
        toggleDictation();
      }}
    >
      <AudioLines
        size={micPrimary ? 18 : 16}
        strokeWidth={1.75}
        aria-hidden="true"
      />
    </button>
  );

  // Idle empty: mic. Idle with a draft: send replaces mic.
  // Dictating: stop occupies the send seat until listening ends.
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
      id={sendButtonId}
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
    <footer className="composer-wrap" data-text-interaction-exclude="">
      {dragging ? <DropOverlay disabled={blocked} scope={scope} /> : null}
      {todos && todos.length > 0 ? <TodoListPanel todos={todos} /> : null}
      {queue.length > 0 ? (
        <QueuePanel
          messages={queue}
          onEdit={onQueueEdit}
          onRemove={onQueueRemove}
          onSend={onQueueSend}
        />
      ) : null}
      <div
        className="composer composer-stacked"
        data-dragging={dragging ? "true" : undefined}
      >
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

        {pendingApproval && !approval ? (
          <ApprovalPendingEntry pending={pendingApproval} />
        ) : null}

        <div className="composer-row">
          {approval ? (
            <ApprovalCard approval={approval} onAnswer={onAnswerApproval} />
          ) : planReview ? (
            <PlanReviewCard ask={planReview} onAnswer={onAnswerPlanReview} />
          ) : question ? (
            <QuestionCard
              ask={question}
              onAnswer={onAnswerQuestion}
              onCancel={onCancelQuestion}
            />
          ) : (
            <>
              <label className="input-wrap" htmlFor={inputId}>
              <span className="sr-only">{t("composer.message")}</span>
              {files.length > 0 || mentions.length > 0 || quotes.length > 0 ? (
                <span className="input-chips">
                  {quotes.map((quote, index) => (
                    <QuotePreview
                      key={`quote-${index}`}
                      text={quote}
                      removal={{
                        label: t("quote.remove"),
                        onRemove: () => removeQuote(index),
                      }}
                    />
                  ))}
                  <Attachments files={files} onRemove={removeFile} />
                  {mentions.map((mention) => (
                    <span
                      key={`${mention.kind}:${mention.path}`}
                      className="composer-chip"
                      title={mention.path}
                    >
                      <button
                        type="button"
                        className="composer-chip-icon-btn"
                        aria-label={t("composer.removeReference", { path: mention.path })}
                        title={t("common.remove")}
                        onClick={() => removeMention(mention)}
                      >
                        <span className="composer-chip-glyph" aria-hidden="true">
                          <span className="composer-chip-glyph-rest">
                            {mention.kind === "dir" ? (
                              <Folder size={12} strokeWidth={1.75} />
                            ) : (
                              <FileText size={12} strokeWidth={1.75} />
                            )}
                          </span>
                          <X
                            className="composer-chip-glyph-close"
                            size={12}
                            strokeWidth={2.2}
                          />
                        </span>
                      </button>
                      <span className="composer-chip-name">
                        {baseName(mention.path)}
                      </span>
                    </span>
                  ))}
                </span>
              ) : null}
              <textarea
                ref={textarea}
                id={inputId}
                className="composer-input"
                rows={1}
                value={value}
                placeholder={
                  transcribing
                    ? t("composer.dictationTranscribing")
                    : listening
                      ? t("composer.dictationListening")
                      : planActive
                        ? t("composer.planPlaceholder")
                        : placeholder ?? t("composer.placeholder")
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
                    // File, quote, and mention chips live outside the draft, so
                    // Backspace at the start removes the chip just before the
                    // caret — the rightmost chip in the row.
                    if (
                      node.selectionStart === node.selectionEnd &&
                      node.selectionStart === 0 &&
                      removeChipBeforeCaret()
                    ) {
                      event.preventDefault();
                      return;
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
                      chooseBuiltin(builtinCandidates[activeSlash]);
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
            </>
          )}
        </div>

        <div className="composer-toolbar">
          <div className="toolbar-left">
            <AddMenu
              onAddFiles={pickFiles}
              onAddScreenshot={
                transport.capabilities().screenshotHotkey
                  ? () => void transport.startScreenshot()
                  : undefined
              }
              onAddPlan={startPlan}
            />
            {planActive ? planChip : null}
          </div>
          <div className="toolbar-right">
            {approval || question ? null : (
              <>
                {showMic ? micButton : null}
                {showSend ? sendButton : null}
              </>
            )}
          </div>
        </div>
      </div>

      <div className="composer-dock">
        <ComposerStats stats={stats} live={live} />
      </div>
      {queue.length > 0 ? (
        <div className="composer-dock-caption">
          {running ? t("queue.interjectHint") : t("queue.resumeHint")}
        </div>
      ) : null}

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
