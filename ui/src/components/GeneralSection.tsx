import { useEffect, useRef, useState } from "react";
import type { KeyboardEvent } from "react";
import { useLocale } from "../lib/locale";
import {
  DEFAULT_SCREENSHOT_SHORTCUT,
  acceleratorFromEvent,
  acceleratorLabel,
} from "../lib/shortcut";
import {
  COLLAPSE_TIMINGS,
  FOLDED_REPLIES,
  TRANSCRIPT_VIEW_MODES,
  normalizeCollapseTiming,
  normalizeFoldedReplies,
  normalizeTranscriptView,
} from "../lib/presentation";
import type {
  CollapseTiming,
  FoldedReplies,
  TranscriptViewMode,
} from "../lib/presentation";
import { transport } from "../transport";
import type { AppearanceInput, Permission, SettingsView } from "../types";
import { DEFAULT_CONTEXT_SIZE_K } from "./models/contextWindow";
import { SettingsSwitch } from "./SettingsSwitch";

const PERMISSIONS: Array<{ value: Permission; labelKey: string }> = [
  { value: "read-only", labelKey: "permission.readOnly" },
  { value: "workspace-write", labelKey: "permission.workspaceWrite" },
  { value: "danger-full-access", labelKey: "permission.fullAccess" },
];

const TRANSCRIPT_LABELS: Record<TranscriptViewMode, string> = {
  compact: "settings.transcript.compact",
  standard: "settings.transcript.standard",
  detailed: "settings.transcript.detailed",
  verbose: "settings.transcript.verbose",
};

const COLLAPSE_LABELS: Record<CollapseTiming, string> = {
  completion: "settings.collapse.completion",
  "next-input": "settings.collapse.nextInput",
};

const FOLDED_REPLY_LABELS: Record<FoldedReplies, string> = {
  all: "settings.foldedReplies.all",
  final: "settings.foldedReplies.final",
};

/** Matches the backend clamp in `normalize_context_size_k`. */
const CONTEXT_SIZE_K_MIN = 8;
const CONTEXT_SIZE_K_MAX = 1024;

function clampContextSizeK(value: number): number {
  return Math.min(CONTEXT_SIZE_K_MAX, Math.max(CONTEXT_SIZE_K_MIN, Math.trunc(value)));
}

function normalizePermission(value: string | undefined): Permission {
  return value === "read-only" || value === "danger-full-access"
    ? value
    : "workspace-write";
}

/** General settings pane: workspace, busy sends, autostart, and access mode. */
export function GeneralSection({
  settings,
  onSaved,
}: {
  settings: SettingsView;
  onSaved: (settings: SettingsView) => void;
}) {
  const { t } = useLocale();
  const [busySend, setBusySend] = useState<"queue" | "now">(
    settings.busySend === "now" ? "now" : "queue",
  );
  const [afterDispatch, setAfterDispatch] = useState<"wait" | "continue">(
    settings.afterDispatch === "wait" ? "wait" : "continue",
  );
  const [onCrashTasks, setOnCrashTasks] = useState<"stop" | "continue">(
    settings.onCrashTasks === "continue" ? "continue" : "stop",
  );
  const [onInterrupt, setOnInterrupt] = useState<"stop" | "message">(
    settings.onInterrupt === "message" ? "message" : "stop",
  );
  const [imageRead, setImageRead] = useState<"tool" | "direct">(
    settings.imageRead === "direct" ? "direct" : "tool",
  );
  const [transcriptView, setTranscriptView] = useState<TranscriptViewMode>(
    normalizeTranscriptView(settings.transcriptView),
  );
  const [collapseTiming, setCollapseTiming] = useState<CollapseTiming>(
    normalizeCollapseTiming(settings.collapseTiming),
  );
  const [foldedReplies, setFoldedReplies] = useState<FoldedReplies>(
    normalizeFoldedReplies(settings.foldedReplies),
  );
  const [busySaving, setBusySaving] = useState(false);
  const [afterDispatchSaving, setAfterDispatchSaving] = useState(false);
  const [multiTask, setMultiTask] = useState<"parallel" | "serial">(
    settings.multiTask === "serial" ? "serial" : "parallel",
  );
  const [multiTaskSaving, setMultiTaskSaving] = useState(false);
  const [multiTaskError, setMultiTaskError] = useState("");
  const [onCrashTasksSaving, setOnCrashTasksSaving] = useState(false);
  const [onInterruptSaving, setOnInterruptSaving] = useState(false);
  const [imageReadSaving, setImageReadSaving] = useState(false);
  const [transcriptSaving, setTranscriptSaving] = useState(false);
  const [busyError, setBusyError] = useState("");
  const [afterDispatchError, setAfterDispatchError] = useState("");
  const [onCrashTasksError, setOnCrashTasksError] = useState("");
  const [onInterruptError, setOnInterruptError] = useState("");
  const [imageReadError, setImageReadError] = useState("");
  const [transcriptError, setTranscriptError] = useState("");
  const [autostart, setAutostart] = useState(false);
  const [autostartSaving, setAutostartSaving] = useState(false);
  const [autostartError, setAutostartError] = useState("");
  const [shortcut, setShortcut] = useState(
    settings.screenshotShortcut ?? DEFAULT_SCREENSHOT_SHORTCUT,
  );
  const [recording, setRecording] = useState(false);
  const [shortcutPending, setShortcutPending] = useState(false);
  const [shortcutError, setShortcutError] = useState("");
  const shortcutInput = useRef<HTMLInputElement>(null);
  // suspend → set → resume must never interleave, or the old hotkey can be
  // re-armed while the new one is still being registered.
  const shortcutQueue = useRef<Promise<void>>(Promise.resolve());
  const [permission, setPermission] = useState<Permission>(
    normalizePermission(settings.permission),
  );
  const [permissionSaving, setPermissionSaving] = useState(false);
  const [permissionError, setPermissionError] = useState("");
  const [contextDraft, setContextDraft] = useState(
    String(settings.contextSizeK ?? DEFAULT_CONTEXT_SIZE_K),
  );
  const [contextSaving, setContextSaving] = useState(false);
  const [contextError, setContextError] = useState("");

  const errorText = (value: unknown) =>
    (value as Error)?.message || String(value);

  useEffect(() => {
    setBusySend(settings.busySend === "now" ? "now" : "queue");
  }, [settings.busySend]);

  useEffect(() => {
    setAfterDispatch(settings.afterDispatch === "wait" ? "wait" : "continue");
  }, [settings.afterDispatch]);

  useEffect(() => {
    setMultiTask(settings.multiTask === "serial" ? "serial" : "parallel");
  }, [settings.multiTask]);

  useEffect(() => {
    setOnCrashTasks(settings.onCrashTasks === "continue" ? "continue" : "stop");
  }, [settings.onCrashTasks]);

  useEffect(() => {
    setOnInterrupt(settings.onInterrupt === "message" ? "message" : "stop");
  }, [settings.onInterrupt]);

  useEffect(() => {
    setImageRead(settings.imageRead === "direct" ? "direct" : "tool");
  }, [settings.imageRead]);

  useEffect(() => {
    setTranscriptView(normalizeTranscriptView(settings.transcriptView));
    setCollapseTiming(normalizeCollapseTiming(settings.collapseTiming));
    setFoldedReplies(normalizeFoldedReplies(settings.foldedReplies));
  }, [settings.transcriptView, settings.collapseTiming, settings.foldedReplies]);

  useEffect(() => {
    setPermission(normalizePermission(settings.permission));
  }, [settings.permission]);

  useEffect(() => {
    setContextDraft(String(settings.contextSizeK ?? DEFAULT_CONTEXT_SIZE_K));
  }, [settings.contextSizeK]);

  // The OS login item is the source of truth, so read it on mount instead of
  // storing a copy in the app database.
  useEffect(() => {
    if (!transport.capabilities().autostart) return;
    let cancelled = false;
    transport
      .getAutostart()
      .then((enabled) => {
        if (!cancelled) setAutostart(enabled);
      })
      .catch((error: unknown) => {
        if (!cancelled) setAutostartError(errorText(error));
      });
    return () => {
      cancelled = true;
    };
  }, []);

  useEffect(() => {
    setShortcut(settings.screenshotShortcut ?? DEFAULT_SCREENSHOT_SHORTCUT);
  }, [settings.screenshotShortcut]);

  // The OS registration is the source of truth while the dialog is open.
  useEffect(() => {
    if (!transport.capabilities().screenshotHotkey) return;
    let cancelled = false;
    transport
      .getScreenshotShortcut()
      .then((value) => {
        if (!cancelled && value) setShortcut(value);
      })
      .catch(() => {});
    return () => {
      cancelled = true;
    };
  }, []);

  // Recording suspends the live hotkey so pressing the current combination
  // does not open the overlay on top of the settings dialog. Cleanup must only
  // run when leaving the recording state; a cleanup on *enter* would re-arm
  // the old hotkey immediately after suspend.
  const enqueueShortcut = <T,>(task: () => Promise<T>): Promise<T> => {
    const next = shortcutQueue.current.then(task, task);
    shortcutQueue.current = next.then(
      () => undefined,
      () => undefined,
    );
    return next;
  };

  useEffect(() => {
    if (!recording) return;
    return () => {
      void enqueueShortcut(() => transport.resumeScreenshotShortcut());
    };
  }, [recording]);

  const startRecording = () => {
    if (recording || shortcutPending) return;
    setShortcutError("");
    setRecording(true);
    void enqueueShortcut(() => transport.suspendScreenshotShortcut());
  };

  const stopRecording = () => {
    if (!recording) return;
    setRecording(false);
    void enqueueShortcut(() => transport.resumeScreenshotShortcut());
  };

  const recordShortcut = async (event: KeyboardEvent<HTMLInputElement>) => {
    event.preventDefault();
    event.stopPropagation();
    if (event.key === "Escape") {
      stopRecording();
      return;
    }
    if (!recording || shortcutPending) return;
    const next = acceleratorFromEvent(event.nativeEvent);
    if (!next) return;

    setShortcutPending(true);
    setShortcutError("");
    try {
      const saved = await enqueueShortcut(() =>
        transport.setScreenshotShortcut(next),
      );
      setShortcut(saved);
      onSaved({ ...settings, screenshotShortcut: saved });
      setRecording(false);
      shortcutInput.current?.blur();
    } catch {
      // Rust restored the previous hotkey; keep showing the old value.
      setShortcutError(t("settings.screenshotError"));
      setRecording(false);
      void enqueueShortcut(() => transport.resumeScreenshotShortcut());
      shortcutInput.current?.blur();
    } finally {
      setShortcutPending(false);
    }
  };

  const saveAutostart = async (next: boolean) => {
    if (autostartSaving || next === autostart) return;
    const previous = autostart;
    setAutostart(next);
    setAutostartSaving(true);
    setAutostartError("");
    try {
      setAutostart(await transport.setAutostart(next));
    } catch (saveError) {
      setAutostart(previous);
      setAutostartError(errorText(saveError));
    } finally {
      setAutostartSaving(false);
    }
  };

  const saveBusySend = async (next: "queue" | "now") => {
    if (busySaving || next === busySend) return;
    const previous = busySend;
    setBusySend(next);
    setBusySaving(true);
    setBusyError("");
    try {
      const saved = await transport.saveAppearance({ busySend: next });
      onSaved({ ...settings, busySend: saved.busySend ?? next });
    } catch (saveError) {
      setBusySend(previous);
      setBusyError(errorText(saveError));
    } finally {
      setBusySaving(false);
    }
  };

  const saveAfterDispatch = async (next: "wait" | "continue") => {
    if (afterDispatchSaving || next === afterDispatch) return;
    const previous = afterDispatch;
    setAfterDispatch(next);
    setAfterDispatchSaving(true);
    setAfterDispatchError("");
    try {
      const saved = await transport.saveAppearance({ afterDispatch: next });
      onSaved({ ...settings, afterDispatch: saved.afterDispatch ?? next });
    } catch (saveError) {
      setAfterDispatch(previous);
      setAfterDispatchError(errorText(saveError));
    } finally {
      setAfterDispatchSaving(false);
    }
  };

  const saveMultiTask = async (next: "parallel" | "serial") => {
    if (multiTaskSaving || next === multiTask) return;
    const previous = multiTask;
    setMultiTask(next);
    setMultiTaskSaving(true);
    setMultiTaskError("");
    try {
      const saved = await transport.saveAppearance({ multiTask: next });
      onSaved({ ...settings, multiTask: saved.multiTask ?? next });
    } catch (saveError) {
      setMultiTask(previous);
      setMultiTaskError(errorText(saveError));
    } finally {
      setMultiTaskSaving(false);
    }
  };

  const saveOnCrashTasks = async (next: "stop" | "continue") => {
    if (onCrashTasksSaving || next === onCrashTasks) return;
    const previous = onCrashTasks;
    setOnCrashTasks(next);
    setOnCrashTasksSaving(true);
    setOnCrashTasksError("");
    try {
      const saved = await transport.saveAppearance({ onCrashTasks: next });
      onSaved({ ...settings, onCrashTasks: saved.onCrashTasks ?? next });
    } catch (saveError) {
      setOnCrashTasks(previous);
      setOnCrashTasksError(errorText(saveError));
    } finally {
      setOnCrashTasksSaving(false);
    }
  };

  const saveOnInterrupt = async (next: "stop" | "message") => {
    if (onInterruptSaving || next === onInterrupt) return;
    const previous = onInterrupt;
    setOnInterrupt(next);
    setOnInterruptSaving(true);
    setOnInterruptError("");
    try {
      const saved = await transport.saveAppearance({ onInterrupt: next });
      onSaved({ ...settings, onInterrupt: saved.onInterrupt ?? next });
    } catch (saveError) {
      setOnInterrupt(previous);
      setOnInterruptError(errorText(saveError));
    } finally {
      setOnInterruptSaving(false);
    }
  };

  const saveImageRead = async (next: "tool" | "direct") => {
    if (imageReadSaving || next === imageRead) return;
    const previous = imageRead;
    setImageRead(next);
    setImageReadSaving(true);
    setImageReadError("");
    try {
      const saved = await transport.saveAppearance({ imageRead: next });
      onSaved({ ...settings, imageRead: saved.imageRead ?? next });
    } catch (saveError) {
      setImageRead(previous);
      setImageReadError(errorText(saveError));
    } finally {
      setImageReadSaving(false);
    }
  };

  const saveTranscript = async (patch: AppearanceInput) => {
    if (transcriptSaving) return;
    setTranscriptSaving(true);
    setTranscriptError("");
    try {
      const saved = await transport.saveAppearance(patch);
      onSaved({
        ...settings,
        transcriptView: saved.transcriptView ?? settings.transcriptView,
        collapseTiming: saved.collapseTiming ?? settings.collapseTiming,
        foldedReplies: saved.foldedReplies ?? settings.foldedReplies,
      });
    } catch (saveError) {
      setTranscriptView(normalizeTranscriptView(settings.transcriptView));
      setCollapseTiming(normalizeCollapseTiming(settings.collapseTiming));
      setFoldedReplies(normalizeFoldedReplies(settings.foldedReplies));
      setTranscriptError(errorText(saveError));
    } finally {
      setTranscriptSaving(false);
    }
  };

  const savePermission = async (next: Permission) => {
    if (permissionSaving || next === permission) return;
    const previous = permission;
    setPermission(next);
    setPermissionSaving(true);
    setPermissionError("");
    try {
      const saved = await transport.applySettings({ permission: next });
      const value = normalizePermission(saved.permission);
      setPermission(value);
      onSaved({ ...settings, permission: value });
    } catch (saveError) {
      setPermission(previous);
      setPermissionError(errorText(saveError));
    } finally {
      setPermissionSaving(false);
    }
  };

  const savedContextK = settings.contextSizeK ?? DEFAULT_CONTEXT_SIZE_K;

  const saveContextSize = async (next: number) => {
    setContextSaving(true);
    setContextError("");
    try {
      const saved = await transport.applySettings({ contextSizeK: next });
      const value = saved.contextSizeK ?? next;
      setContextDraft(String(value));
      onSaved({ ...settings, contextSizeK: value });
    } catch (saveError) {
      setContextDraft(String(savedContextK));
      setContextError(errorText(saveError));
    } finally {
      setContextSaving(false);
    }
  };

  const commitContextSize = () => {
    const parsed = Number.parseInt(contextDraft.trim(), 10);
    if (!Number.isFinite(parsed)) {
      setContextDraft(String(savedContextK));
      return;
    }
    const next = clampContextSizeK(parsed);
    setContextDraft(String(next));
    if (next === savedContextK || contextSaving) return;
    void saveContextSize(next);
  };

  return (
    <div className="settings-form">
      <section className="settings-section">
        <h3 className="settings-section-title">{t("agent.workspace")}</h3>
        <label className="settings-field">
          <span>{t("agent.workdir")}</span>
          <input
            value={settings.workdir}
            placeholder={t("agent.workdirPlaceholder")}
            title={settings.workdir}
            autoComplete="off"
            spellCheck={false}
            readOnly
            aria-readonly="true"
          />
        </label>
        <p className="settings-hint">{t("agent.workdirHint")}</p>
      </section>

      <section className="settings-section">
        <div className="settings-row">
          <div className="settings-row-text">
            <h3 className="settings-row-title">{t("agent.busySend")}</h3>
            <p className="settings-hint">{t("agent.busySendHint")}</p>
          </div>
          <select
            className="settings-select"
            aria-label={t("agent.busySend")}
            value={busySend}
            disabled={busySaving}
            onChange={(event) =>
              void saveBusySend(event.target.value === "now" ? "now" : "queue")
            }
          >
            <option value="queue">{t("agent.busySend.queue")}</option>
            <option value="now">{t("agent.busySend.now")}</option>
          </select>
        </div>
        {busyError ? <div className="settings-error">{busyError}</div> : null}
      </section>

      <section className="settings-section">
        <div className="settings-row">
          <div className="settings-row-text">
            <h3 className="settings-row-title">{t("agent.afterDispatch")}</h3>
            <p className="settings-hint">{t("agent.afterDispatchHint")}</p>
          </div>
          <select
            className="settings-select"
            aria-label={t("agent.afterDispatch")}
            value={afterDispatch}
            disabled={afterDispatchSaving}
            onChange={(event) =>
              void saveAfterDispatch(event.target.value === "wait" ? "wait" : "continue")
            }
          >
            <option value="continue">{t("agent.afterDispatch.continue")}</option>
            <option value="wait">{t("agent.afterDispatch.wait")}</option>
          </select>
        </div>
        {afterDispatchError ? (
          <div className="settings-error">{afterDispatchError}</div>
        ) : null}
      </section>

      <section className="settings-section">
        <div className="settings-row">
          <div className="settings-row-text">
            <h3 className="settings-row-title">{t("agent.multiTask")}</h3>
            <p className="settings-hint">{t("agent.multiTaskHint")}</p>
          </div>
          <select
            className="settings-select"
            aria-label={t("agent.multiTask")}
            value={multiTask}
            disabled={multiTaskSaving}
            onChange={(event) =>
              void saveMultiTask(event.target.value === "serial" ? "serial" : "parallel")
            }
          >
            <option value="serial">{t("agent.multiTask.serial")}</option>
            <option value="parallel">{t("agent.multiTask.parallel")}</option>
          </select>
        </div>
        {multiTaskError ? (
          <div className="settings-error">{multiTaskError}</div>
        ) : null}
      </section>

      <section className="settings-section">
        <div className="settings-row">
          <div className="settings-row-text">
            <h3 className="settings-row-title">{t("agent.onCrashTasks")}</h3>
            <p className="settings-hint">{t("agent.onCrashTasksHint")}</p>
          </div>
          <select
            className="settings-select"
            aria-label={t("agent.onCrashTasks")}
            value={onCrashTasks}
            disabled={onCrashTasksSaving}
            onChange={(event) =>
              void saveOnCrashTasks(event.target.value === "continue" ? "continue" : "stop")
            }
          >
            <option value="stop">{t("agent.onCrashTasks.stop")}</option>
            <option value="continue">{t("agent.onCrashTasks.continue")}</option>
          </select>
        </div>
        {onCrashTasksError ? (
          <div className="settings-error">{onCrashTasksError}</div>
        ) : null}
      </section>

      <section className="settings-section">
        <div className="settings-row">
          <div className="settings-row-text">
            <h3 className="settings-row-title">{t("agent.onInterrupt")}</h3>
            <p className="settings-hint">{t("agent.onInterruptHint")}</p>
          </div>
          <select
            className="settings-select"
            aria-label={t("agent.onInterrupt")}
            value={onInterrupt}
            disabled={onInterruptSaving}
            onChange={(event) =>
              void saveOnInterrupt(event.target.value === "message" ? "message" : "stop")
            }
          >
            <option value="stop">{t("agent.onInterrupt.stop")}</option>
            <option value="message">{t("agent.onInterrupt.message")}</option>
          </select>
        </div>
        {onInterruptError ? (
          <div className="settings-error">{onInterruptError}</div>
        ) : null}
      </section>

      <section className="settings-section">
        <div className="settings-row">
          <div className="settings-row-text">
            <h3 className="settings-row-title">{t("agent.imageRead")}</h3>
            <p className="settings-hint">{t("agent.imageReadHint")}</p>
          </div>
          <select
            className="settings-select"
            aria-label={t("agent.imageRead")}
            value={imageRead}
            disabled={imageReadSaving}
            onChange={(event) =>
              void saveImageRead(event.target.value === "direct" ? "direct" : "tool")
            }
          >
            <option value="tool">{t("agent.imageRead.tool")}</option>
            <option value="direct">{t("agent.imageRead.direct")}</option>
          </select>
        </div>
        {imageReadError ? (
          <div className="settings-error">{imageReadError}</div>
        ) : null}
      </section>

      <section className="settings-section">
        <div className="settings-row">
          <div className="settings-row-text">
            <h3 className="settings-row-title">{t("settings.transcript.title")}</h3>
            <p className="settings-hint">{t("settings.transcript.description")}</p>
          </div>
          <select
            className="settings-select"
            aria-label={t("settings.transcript.title")}
            value={transcriptView}
            disabled={transcriptSaving}
            onChange={(event) => {
              const next = normalizeTranscriptView(event.target.value);
              setTranscriptView(next);
              void saveTranscript({ transcriptView: next });
            }}
          >
            {TRANSCRIPT_VIEW_MODES.map((mode) => (
              <option key={mode} value={mode}>
                {t(TRANSCRIPT_LABELS[mode])}
              </option>
            ))}
          </select>
        </div>

        <div className="settings-row">
          <div className="settings-row-text">
            <h3 className="settings-row-title">{t("settings.collapse.title")}</h3>
            <p className="settings-hint">{t("settings.collapse.description")}</p>
          </div>
          <select
            className="settings-select"
            aria-label={t("settings.collapse.title")}
            value={collapseTiming}
            disabled={transcriptSaving}
            onChange={(event) => {
              const next = normalizeCollapseTiming(event.target.value);
              setCollapseTiming(next);
              void saveTranscript({ collapseTiming: next });
            }}
          >
            {COLLAPSE_TIMINGS.map((timing) => (
              <option key={timing} value={timing}>
                {t(COLLAPSE_LABELS[timing])}
              </option>
            ))}
          </select>
        </div>

        <div className="settings-row">
          <div className="settings-row-text">
            <h3 className="settings-row-title">{t("settings.foldedReplies.title")}</h3>
            <p className="settings-hint">{t("settings.foldedReplies.description")}</p>
          </div>
          <select
            className="settings-select"
            aria-label={t("settings.foldedReplies.title")}
            value={foldedReplies}
            disabled={transcriptSaving}
            onChange={(event) => {
              const next = normalizeFoldedReplies(event.target.value);
              setFoldedReplies(next);
              void saveTranscript({ foldedReplies: next });
            }}
          >
            {FOLDED_REPLIES.map((replies) => (
              <option key={replies} value={replies}>
                {t(FOLDED_REPLY_LABELS[replies])}
              </option>
            ))}
          </select>
        </div>
        {transcriptError ? (
          <div className="settings-error">{transcriptError}</div>
        ) : null}
      </section>

      <section className="settings-section">
        <div className="settings-row">
          <div className="settings-row-text">
            <h3 className="settings-row-title">{t("agent.contextSize")}</h3>
            <p className="settings-hint">{t("agent.contextSizeHint")}</p>
          </div>
          <div className="settings-k-input-wrap">
            <input
              className="settings-k-input"
              type="text"
              inputMode="numeric"
              autoComplete="off"
              spellCheck={false}
              value={contextDraft}
              aria-label={t("agent.contextSize")}
              disabled={contextSaving}
              onChange={(event) => setContextDraft(event.target.value)}
              onBlur={() => commitContextSize()}
              onKeyDown={(event) => {
                if (event.key === "Enter") {
                  event.preventDefault();
                  (event.currentTarget as HTMLInputElement).blur();
                }
              }}
            />
            <span className="settings-k-suffix">{t("agent.contextSizeUnit")}</span>
          </div>
        </div>
        {contextError ? (
          <div className="settings-error">{contextError}</div>
        ) : null}
      </section>

      {transport.capabilities().autostart ||
      transport.capabilities().screenshotHotkey ? (
        <section className="settings-section">
          {transport.capabilities().autostart ? (
            <>
              <div className="settings-row">
                <div className="settings-row-text">
                  <h3 className="settings-row-title">{t("agent.autostart")}</h3>
                  <p className="settings-hint">{t("agent.autostartHint")}</p>
                </div>
                <SettingsSwitch
                  checked={autostart}
                  disabled={autostartSaving}
                  label={t("agent.autostart")}
                  onChange={(next) => void saveAutostart(next)}
                />
              </div>
              {autostartError ? (
                <div className="settings-error">{autostartError}</div>
              ) : null}
            </>
          ) : null}
          {transport.capabilities().screenshotHotkey ? (
            <>
              <div className="settings-row">
                <div className="settings-row-text">
                  <h3 className="settings-row-title">{t("settings.screenshot")}</h3>
                  <p className="settings-hint">{t("settings.screenshotHint")}</p>
                </div>
                <input
                  ref={shortcutInput}
                  className="settings-shortcut-input"
                  type="text"
                  readOnly
                  aria-label={t("settings.screenshot")}
                  value={
                    recording
                      ? t("settings.screenshotRecording")
                      : acceleratorLabel(shortcut)
                  }
                  aria-busy={shortcutPending}
                  onFocus={startRecording}
                  onClick={startRecording}
                  onBlur={stopRecording}
                  onKeyDown={(event) => void recordShortcut(event)}
                />
              </div>
              {shortcutError ? (
                <div className="settings-error">{shortcutError}</div>
              ) : null}
            </>
          ) : null}
        </section>
      ) : null}

      <section className="settings-section">
        <div className="settings-row">
          <div className="settings-row-text">
            <h3 className="settings-row-title">{t("agent.accessMode")}</h3>
            <p className="settings-hint">{t("agent.accessModeHint")}</p>
          </div>
          <select
            className="settings-select"
            aria-label={t("agent.accessMode")}
            value={permission}
            disabled={permissionSaving}
            onChange={(event) =>
              void savePermission(normalizePermission(event.target.value))
            }
          >
            {PERMISSIONS.map((option) => (
              <option key={option.value} value={option.value}>
                {t(option.labelKey)}
              </option>
            ))}
          </select>
        </div>
        {permissionError ? (
          <div className="settings-error">{permissionError}</div>
        ) : null}
      </section>
    </div>
  );
}
