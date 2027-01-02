import { useEffect, useState } from "react";
import { useLocale } from "../lib/locale";
import { toast } from "../lib/toast";
import { transport } from "../transport";
import type { SettingsView } from "../types";
import { SettingsSwitch } from "./SettingsSwitch";

export function VoiceAssistantSection({
  settings,
  onSaved,
}: {
  settings: SettingsView;
  onSaved: (settings: SettingsView) => void;
}) {
  const { t } = useLocale();
  const [autoTts, setAutoTts] = useState(settings.autoTts === true);
  const [saving, setSaving] = useState(false);

  useEffect(() => {
    setAutoTts(settings.autoTts === true);
  }, [settings.autoTts]);

  const saveAutoTts = async (next: boolean) => {
    if (saving || next === autoTts) return;
    const previous = autoTts;
    setAutoTts(next);
    setSaving(true);
    try {
      const saved = await transport.saveAppearance({ autoTts: next });
      onSaved({ ...settings, autoTts: saved.autoTts === true });
    } catch (error) {
      setAutoTts(previous);
      toast.error((error as Error)?.message || String(error));
    } finally {
      setSaving(false);
    }
  };

  return (
    <div className="settings-form">
      <section className="settings-section">
        <div className="settings-row">
          <div className="settings-row-text">
            <h3 className="settings-row-title">{t("settings.voice.autoTts.title")}</h3>
            <p className="settings-hint">{t("settings.voice.autoTts.description")}</p>
          </div>
          <SettingsSwitch
            checked={autoTts}
            disabled={saving}
            label={t("settings.voice.autoTts.title")}
            onChange={(next) => void saveAutoTts(next)}
          />
        </div>
      </section>
    </div>
  );
}
