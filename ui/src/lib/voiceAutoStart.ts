import { detectLocale, translate } from "../locale/translate";
import { transport } from "../transport";
import { preferredAsrCatalogId, preferredTtsCatalogId, VOICE_OFF } from "./voiceCatalog";
import { withVoiceEnsure } from "./voiceEnsure";

let generation = 0;

/** Start the locally chosen TTS/ASR engines and toast progress at the top of the window. */
export async function autoStartVoiceModels() {
  const token = ++generation;
  const locale = detectLocale();
  const tts = preferredTtsCatalogId();
  const asr = preferredAsrCatalogId();
  if (tts !== VOICE_OFF) {
    try {
      await withVoiceEnsure(
        () => transport.ttsEnsure({ catalogId: tts }),
        {
          preparing: translate(locale, "tts.preparing"),
          ready: translate(locale, "tts.ready"),
        },
        () => transport.ttsStatus(),
        { immediate: true },
      );
    } catch {
      /* toast already covers ensure failures at the call site when speaking */
    }
  }
  if (token !== generation) return;
  if (asr !== VOICE_OFF) {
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
