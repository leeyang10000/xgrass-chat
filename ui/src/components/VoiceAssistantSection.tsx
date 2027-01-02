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
  const [autoAsrSend, setAutoAsrSend] = useState(settings.autoAsrSend === true);
  const [saving, setSaving] = useState(false);

  useEffect(() => {
    setAutoTts(settings.autoTts === true);
  }, [settings.autoTts]);

  useEffect(() => {
    setAutoAsrSend(settings.autoAsrSend === true);
  }, [settings.autoAsrSend]);

  const saveVoice = async (patch: { autoTts?: boolean; autoAsrSend?: boolean }) => {
    if (saving) return;
    if (patch.autoTts !== undefined && patch.autoTts === autoTts) return;
    if (patch.autoAsrSend !== undefined && patch.autoAsrSend === autoAsrSend) return;
    const previousTts = autoTts;
    const previousAsr = autoAsrSend;
    if (patch.autoTts !== undefined) setAutoTts(patch.autoTts);
    if (patch.autoAsrSend !== undefined) setAutoAsrSend(patch.autoAsrSend);
    setSaving(true);
    try {
      const saved = await transport.saveAppearance(patch);
      onSaved({
        ...settings,
        autoTts: saved.autoTts === true,
        autoAsrSend: saved.autoAsrSend === true,
      });
    } catch (error) {
      setAutoTts(previousTts);
      setAutoAsrSend(previousAsr);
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
            onChange={(next) => void saveVoice({ autoTts: next })}
          />
        </div>
        <div className="settings-row">
          <div className="settings-row-text">
            <h3 className="settings-row-title">{t("settings.voice.autoAsrSend.title")}</h3>
            <p className="settings-hint">{t("settings.voice.autoAsrSend.description")}</p>
          </div>
          <SettingsSwitch
            checked={autoAsrSend}
            disabled={saving}
            label={t("settings.voice.autoAsrSend.title")}
            onChange={(next) => void saveVoice({ autoAsrSend: next })}
          />
        </div>
      </section>
    </div>
  );
}
