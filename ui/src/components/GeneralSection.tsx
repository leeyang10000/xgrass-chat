import { useEffect, useRef, useState } from "react";
import { useLocale } from "../lib/locale";
import { transport } from "../transport";
import type { Permission, SettingsView } from "../types";
import { SettingsSwitch } from "./SettingsSwitch";

const PERMISSIONS: Array<{ value: Permission; labelKey: string }> = [
  { value: "read-only", labelKey: "permission.readOnly" },
  { value: "workspace-write", labelKey: "permission.workspaceWrite" },
  { value: "danger-full-access", labelKey: "permission.fullAccess" },
];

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
  const [workdir, setWorkdir] = useState(settings.workdir);
  const [busySend, setBusySend] = useState<"queue" | "now">(
    settings.busySend === "now" ? "now" : "queue",
  );
  const [saving, setSaving] = useState(false);
  const [busySaving, setBusySaving] = useState(false);
  const [workdirError, setWorkdirError] = useState("");
  const [busyError, setBusyError] = useState("");
  const [autostart, setAutostart] = useState(false);
  const [autostartSaving, setAutostartSaving] = useState(false);
  const [autostartError, setAutostartError] = useState("");
  const [permission, setPermission] = useState<Permission>(
    normalizePermission(settings.permission),
  );
  const [permissionSaving, setPermissionSaving] = useState(false);
  const [permissionError, setPermissionError] = useState("");
  const [contextK, setContextK] = useState(settings.contextSizeK ?? 128);
  const [contextSaving, setContextSaving] = useState(false);
  const [contextError, setContextError] = useState("");
  const contextTimer = useRef<ReturnType<typeof setTimeout> | null>(null);

  const errorText = (value: unknown) =>
    (value as Error)?.message || String(value);

  useEffect(() => {
    setWorkdir(settings.workdir);
  }, [settings.workdir]);

  useEffect(() => {
    setBusySend(settings.busySend === "now" ? "now" : "queue");
  }, [settings.busySend]);

  useEffect(() => {
    setPermission(normalizePermission(settings.permission));
  }, [settings.permission]);

  useEffect(() => {
    setContextK(settings.contextSizeK ?? 128);
  }, [settings.contextSizeK]);

  useEffect(
    () => () => {
      if (contextTimer.current) clearTimeout(contextTimer.current);
    },
    [],
  );

  // The OS login item is the source of truth, so read it on mount instead of
  // storing a copy in the app database.
  useEffect(() => {
    if (!transport.isDesktop) return;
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
      // Only take the busy field back so an unsaved workdir draft is not reset.
      onSaved({ ...settings, busySend: saved.busySend ?? next });
    } catch (saveError) {
      setBusySend(previous);
      setBusyError(errorText(saveError));
    } finally {
      setBusySaving(false);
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

  const saveContextSize = async (next: number) => {
    setContextSaving(true);
    setContextError("");
    try {
      const saved = await transport.applySettings({ contextSizeK: next });
      const value = saved.contextSizeK ?? next;
      setContextK(value);
      onSaved({ ...settings, contextSizeK: value });
    } catch (saveError) {
      setContextError(errorText(saveError));
    } finally {
      setContextSaving(false);
    }
  };

  // Debounce the drag so a slider gesture writes one setting, not one per step.
  const pushContextSize = (next: number) => {
    setContextK(next);
    if (contextTimer.current) clearTimeout(contextTimer.current);
    contextTimer.current = setTimeout(() => {
      contextTimer.current = null;
      void saveContextSize(next);
    }, 300);
  };

  const save = async () => {
    if (saving) return;
    setSaving(true);
    setWorkdirError("");
    try {
      const saved = await transport.applySettings({ workdir: workdir.trim() });
      onSaved(saved);
      setWorkdir(saved.workdir);
    } catch (saveError) {
      setWorkdirError(errorText(saveError));
    } finally {
      setSaving(false);
    }
  };

  return (
    <div className="settings-form">
      <section className="settings-section">
        <h3 className="settings-section-title">{t("agent.workspace")}</h3>
        <label className="settings-field">
          <span>{t("agent.workdir")}</span>
          <input
            value={workdir}
            placeholder={t("agent.workdirPlaceholder")}
            autoComplete="off"
            spellCheck={false}
            onChange={(event) => setWorkdir(event.target.value)}
          />
        </label>
        <p className="settings-hint">{t("agent.workdirHint")}</p>
        {workdirError ? (
          <div className="settings-error">{workdirError}</div>
        ) : null}
        <div className="settings-actions">
          <button
            type="button"
            className="settings-save"
            disabled={saving}
            onClick={() => void save()}
          >
            {saving ? t("agent.saving") : t("agent.save")}
          </button>
        </div>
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
            <h3 className="settings-row-title">{t("agent.contextSize")}</h3>
            <p className="settings-hint">{t("agent.contextSizeHint")}</p>
          </div>
          <div className="settings-slider-wrap">
            <input
              className="settings-slider"
              type="range"
              min={8}
              max={1024}
              step={8}
              value={contextK}
              aria-label={t("agent.contextSize")}
              disabled={contextSaving}
              onChange={(event) => pushContextSize(Number(event.target.value))}
            />
            <span className="settings-slider-value">{contextK}K</span>
          </div>
        </div>
        {contextError ? (
          <div className="settings-error">{contextError}</div>
        ) : null}
      </section>

      {transport.isDesktop ? (
        <section className="settings-section">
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
