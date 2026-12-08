import { useEffect, useState } from "react";
import { useLocale } from "../lib/locale";
import { transport } from "../transport";
import type { SettingsView } from "../types";

/** General settings pane: workspace, busy sends, and desktop autostart. */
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

  const errorText = (value: unknown) =>
    (value as Error)?.message || String(value);

  useEffect(() => {
    setWorkdir(settings.workdir);
  }, [settings.workdir]);

  useEffect(() => {
    setBusySend(settings.busySend === "now" ? "now" : "queue");
  }, [settings.busySend]);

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

      {transport.isDesktop ? (
        <section className="settings-section">
          <div className="settings-row">
            <div className="settings-row-text">
              <h3 className="settings-row-title">{t("agent.autostart")}</h3>
              <p className="settings-hint">{t("agent.autostartHint")}</p>
            </div>
            <label className="settings-check">
              <input
                type="checkbox"
                checked={autostart}
                disabled={autostartSaving}
                aria-label={t("agent.autostart")}
                onChange={() => void saveAutostart(!autostart)}
              />
            </label>
          </div>
          {autostartError ? (
            <div className="settings-error">{autostartError}</div>
          ) : null}
        </section>
      ) : null}
    </div>
  );
}
