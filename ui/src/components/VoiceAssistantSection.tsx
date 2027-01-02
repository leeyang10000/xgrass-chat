import { useState } from "react";
import { useLocale } from "../lib/locale";
import { autoStartVoiceModels } from "../lib/voiceAutoStart";
import { ASR_CATALOG_IDS, TTS_CATALOG_IDS } from "../lib/voiceCatalog";
import {
  loadVoicePrefs,
  saveVoicePrefs,
  voiceModelsToStart,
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
    setPrefs(next);
    const start = voiceModelsToStart(prefs, next);
    if (!start.tts && !start.asr) return;
    setSaving(true);
    void autoStartVoiceModels(start).finally(() => setSaving(false));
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
          <SettingsSwitch
            checked={prefs.autoTts}
            disabled={saving}
            label={t("settings.voice.autoTts.title")}
            onChange={(next) => saveVoice({ autoTts: next })}
          />
        </div>
        <div className="settings-row">
          <div className="settings-row-text">
            <h3 className="settings-row-title">{t("settings.voice.ttsModel.title")}</h3>
            <p className="settings-hint">{t("settings.voice.ttsModel.description")}</p>
          </div>
          <select
            className="settings-select settings-select-wide"
            aria-label={t("settings.voice.ttsModel.title")}
            value={prefs.ttsModel}
            disabled={saving}
            onChange={(event) => saveVoice({ ttsModel: event.target.value })}
          >
            {TTS_CATALOG_IDS.map((id) => (
              <option key={id} value={id}>
                {t(`settings.voice.model.${id}`)}
              </option>
            ))}
          </select>
        </div>
      </section>
      <section className="settings-section">
        <div className="settings-row">
          <div className="settings-row-text">
            <h3 className="settings-row-title">{t("settings.voice.autoAsr.title")}</h3>
            <p className="settings-hint">{t("settings.voice.autoAsr.description")}</p>
          </div>
          <SettingsSwitch
            checked={prefs.autoAsr}
            disabled={saving}
            label={t("settings.voice.autoAsr.title")}
            onChange={(next) => saveVoice({ autoAsr: next })}
          />
        </div>
        <div className="settings-row">
          <div className="settings-row-text">
            <h3 className="settings-row-title">{t("settings.voice.asrModel.title")}</h3>
            <p className="settings-hint">{t("settings.voice.asrModel.description")}</p>
          </div>
          <select
            className="settings-select settings-select-wide"
            aria-label={t("settings.voice.asrModel.title")}
            value={prefs.asrModel}
            disabled={saving}
            onChange={(event) => saveVoice({ asrModel: event.target.value })}
          >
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
