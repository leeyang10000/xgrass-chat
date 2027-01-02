import { detectLocale, translate } from "../locale/translate";
import { transport } from "../transport";
import { ttsStatusForCatalog } from "./voiceCatalog";
import { withVoiceEnsure } from "./voiceEnsure";
import { loadVoicePrefs } from "./voicePrefs";

let generation = 0;

/** Start the locally chosen TTS/ASR engines and toast progress at the top of the window. */
export async function autoStartVoiceModels(only = { tts: true, asr: true }) {
  const token = ++generation;
  const locale = detectLocale();
  const { autoTts, ttsModel: tts, autoAsr, asrModel: asr } = loadVoicePrefs();
  if (only.tts && autoTts) {
    try {
      await withVoiceEnsure(
        () => transport.ttsEnsure({ catalogId: tts }),
        {
          preparing: translate(locale, "tts.preparing"),
          ready: translate(locale, "tts.ready"),
        },
        async () => ttsStatusForCatalog(await transport.ttsStatus(), tts),
        { immediate: true },
      );
    } catch {
      /* toast already covers ensure failures at the call site when speaking */
    }
  }
  if (token !== generation) return;
  if (only.asr && autoAsr) {
    try {
      await withVoiceEnsure(
        () => transport.asrEnsure({ catalogId: asr }),
        {
          preparing: translate(locale, "composer.dictationPreparing"),
          ready: translate(locale, "composer.dictationReady"),
        },
        () => transport.asrStatus(),
        { immediate: true },
      );
    } catch {
      /* hold-to-speak / dictation will surface a later error if ASR is still down */
    }
  }
}
