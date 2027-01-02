import { useState } from "react";
import { useLocale } from "../lib/locale";
import { autoStartVoiceModels } from "../lib/voiceAutoStart";
import {
  ASR_CATALOG_IDS,
  TTS_CATALOG_IDS,
  VOICE_OFF,
} from "../lib/voiceCatalog";
import {
  loadVoicePrefs,
  saveVoicePrefs,
  type VoicePrefs,
} from "../lib/voicePrefs";
import { SettingsSwitch } from "./SettingsSwitch";

export function VoiceAssistantSection() {
  const { t } = useLocale();
  const [prefs, setPrefs] = useState<VoicePrefs>(() => loadVoicePrefs());
  const [saving, setSaving] = useState(false);

  const saveVoice = (patch: Partial<VoicePrefs>) => {
    if (saving) return;
    const next = saveVoicePrefs({ ...prefs, ...patch });
    if (
      next.autoTtsModel === prefs.autoTtsModel &&
      next.autoAsrModel === prefs.autoAsrModel &&
      next.autoAsrSend === prefs.autoAsrSend
    ) {
      return;
    }
    setPrefs(next);
    setSaving(true);
    void autoStartVoiceModels().finally(() => setSaving(false));
  };

  return (
    <div className="settings-form">
      <section className="settings-section">
        <p className="settings-hint">{t("settings.voice.localHint")}</p>
        <div className="settings-row">
          <div className="settings-row-text">
            <h3 className="settings-row-title">{t("settings.voice.autoTts.title")}</h3>
            <p className="settings-hint">{t("settings.voice.autoTts.description")}</p>
          </div>
          <select
            className="settings-select settings-select-wide"
            aria-label={t("settings.voice.autoTts.title")}
            value={prefs.autoTtsModel}
            disabled={saving}
            onChange={(event) => saveVoice({ autoTtsModel: event.target.value })}
          >
            <option value={VOICE_OFF}>{t("settings.voice.off")}</option>
            {TTS_CATALOG_IDS.map((id) => (
              <option key={id} value={id}>
                {t(`settings.voice.model.${id}`)}
              </option>
            ))}
          </select>
        </div>
        <div className="settings-row">
          <div className="settings-row-text">
            <h3 className="settings-row-title">{t("settings.voice.autoAsr.title")}</h3>
            <p className="settings-hint">{t("settings.voice.autoAsr.description")}</p>
          </div>
          <select
            className="settings-select settings-select-wide"
            aria-label={t("settings.voice.autoAsr.title")}
            value={prefs.autoAsrModel}
            disabled={saving}
            onChange={(event) => saveVoice({ autoAsrModel: event.target.value })}
          >
            <option value={VOICE_OFF}>{t("settings.voice.off")}</option>
            {ASR_CATALOG_IDS.map((id) => (
              <option key={id} value={id}>
                {t(`settings.voice.model.${id}`)}
              </option>
            ))}
          </select>
        </div>
        <div className="settings-row">
          <div className="settings-row-text">
            <h3 className="settings-row-title">{t("settings.voice.autoAsrSend.title")}</h3>
            <p className="settings-hint">{t("settings.voice.autoAsrSend.description")}</p>
          </div>
          <SettingsSwitch
            checked={prefs.autoAsrSend}
            disabled={saving}
            label={t("settings.voice.autoAsrSend.title")}
            onChange={(next) => saveVoice({ autoAsrSend: next })}
          />
        </div>
      </section>
    </div>
  );
}
