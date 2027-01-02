import { useEffect, useState } from "react";
import { useLocale } from "../lib/locale";
import { toast } from "../lib/toast";
import {
  ASR_CATALOG_IDS,
  TTS_CATALOG_IDS,
  VOICE_OFF,
  normalizeAsrCatalogId,
  normalizeTtsCatalogId,
} from "../lib/voiceCatalog";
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
  const [autoTtsModel, setAutoTtsModel] = useState(() =>
    normalizeTtsCatalogId(settings.autoTtsModel ?? (settings.autoTts ? "mili-tts" : VOICE_OFF)),
  );
  const [autoAsrModel, setAutoAsrModel] = useState(() =>
    normalizeAsrCatalogId(settings.autoAsrModel),
  );
  const [autoAsrSend, setAutoAsrSend] = useState(settings.autoAsrSend === true);
  const [saving, setSaving] = useState(false);

  useEffect(() => {
    setAutoTtsModel(
      normalizeTtsCatalogId(settings.autoTtsModel ?? (settings.autoTts ? "mili-tts" : VOICE_OFF)),
    );
  }, [settings.autoTts, settings.autoTtsModel]);

  useEffect(() => {
    setAutoAsrModel(normalizeAsrCatalogId(settings.autoAsrModel));
  }, [settings.autoAsrModel]);

  useEffect(() => {
    setAutoAsrSend(settings.autoAsrSend === true);
  }, [settings.autoAsrSend]);

  const saveVoice = async (patch: {
    autoTtsModel?: string;
    autoAsrModel?: string;
    autoAsrSend?: boolean;
  }) => {
    if (saving) return;
    if (patch.autoTtsModel !== undefined && patch.autoTtsModel === autoTtsModel) return;
    if (patch.autoAsrModel !== undefined && patch.autoAsrModel === autoAsrModel) return;
    if (patch.autoAsrSend !== undefined && patch.autoAsrSend === autoAsrSend) return;
    const previousTts = autoTtsModel;
    const previousAsr = autoAsrModel;
    const previousSend = autoAsrSend;
    if (patch.autoTtsModel !== undefined) setAutoTtsModel(patch.autoTtsModel);
    if (patch.autoAsrModel !== undefined) setAutoAsrModel(patch.autoAsrModel);
    if (patch.autoAsrSend !== undefined) setAutoAsrSend(patch.autoAsrSend);
    setSaving(true);
    try {
      const saved = await transport.saveAppearance(patch);
      onSaved({
        ...settings,
        autoTts: saved.autoTts === true,
        autoTtsModel: saved.autoTtsModel ?? VOICE_OFF,
        autoAsrModel: saved.autoAsrModel ?? VOICE_OFF,
        autoAsrSend: saved.autoAsrSend === true,
      });
    } catch (error) {
      setAutoTtsModel(previousTts);
      setAutoAsrModel(previousAsr);
      setAutoAsrSend(previousSend);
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
          <select
            className="settings-select settings-select-wide"
            aria-label={t("settings.voice.autoTts.title")}
            value={autoTtsModel}
            disabled={saving}
            onChange={(event) => void saveVoice({ autoTtsModel: event.target.value })}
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
            value={autoAsrModel}
            disabled={saving}
            onChange={(event) => void saveVoice({ autoAsrModel: event.target.value })}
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
