import { useEffect, useState } from "react";
import { useLocale } from "../lib/locale";
import { transport } from "../transport";
import type { SettingsView } from "../types";

/** Agent settings pane: the workspace the file and shell tools operate in. */
export function AgentSection({
  settings,
  onSaved,
}: {
  settings: SettingsView;
  onSaved: (settings: SettingsView) => void;
}) {
  const { t } = useLocale();
  const [workdir, setWorkdir] = useState(settings.workdir);
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState("");

  useEffect(() => {
    setWorkdir(settings.workdir);
  }, [settings.workdir]);

  const save = async () => {
    if (saving) return;
    setSaving(true);
    setError("");
    try {
      const saved = await transport.applySettings({ workdir: workdir.trim() });
      onSaved(saved);
      setWorkdir(saved.workdir);
    } catch (saveError) {
      setError((saveError as Error)?.message || String(saveError));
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
        {error ? <div className="settings-error">{error}</div> : null}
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
    </div>
  );
}
