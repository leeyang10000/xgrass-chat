import {
  normalizeAsrCatalogId,
  normalizeTtsCatalogId,
  setVoiceCatalogPrefs,
  VOICE_OFF,
} from "./voiceCatalog.ts";

export const VOICE_PREFS_KEY = "xgrass.voicePrefs";

export type VoicePrefs = {
  autoTtsModel: string;
  autoAsrModel: string;
  autoAsrSend: boolean;
};

export const DEFAULT_VOICE_PREFS: VoicePrefs = {
  autoTtsModel: VOICE_OFF,
  autoAsrModel: VOICE_OFF,
  autoAsrSend: false,
};

const listeners = new Set<() => void>();
let cached: VoicePrefs | null = null;

function emit() {
  for (const listener of listeners) listener();
}

export function normalizeVoicePrefs(value: unknown): VoicePrefs {
  const raw = value && typeof value === "object" ? (value as Record<string, unknown>) : {};
  const legacyTts = raw.autoTts === true ? "mili-tts" : VOICE_OFF;
  return {
    autoTtsModel: normalizeTtsCatalogId(
      typeof raw.autoTtsModel === "string" ? raw.autoTtsModel : legacyTts,
    ),
    autoAsrModel: normalizeAsrCatalogId(
      typeof raw.autoAsrModel === "string" ? raw.autoAsrModel : undefined,
    ),
    autoAsrSend: raw.autoAsrSend === true,
  };
}

function readStored(): VoicePrefs {
  try {
    const raw = localStorage.getItem(VOICE_PREFS_KEY);
    if (!raw) return { ...DEFAULT_VOICE_PREFS };
    return normalizeVoicePrefs(JSON.parse(raw) as unknown);
  } catch {
    return { ...DEFAULT_VOICE_PREFS };
  }
}

export function loadVoicePrefs(): VoicePrefs {
  if (!cached) {
    cached = readStored();
    setVoiceCatalogPrefs({ tts: cached.autoTtsModel, asr: cached.autoAsrModel });
  }
  return cached;
}

export function saveVoicePrefs(prefs: VoicePrefs): VoicePrefs {
  cached = normalizeVoicePrefs(prefs);
  try {
    localStorage.setItem(VOICE_PREFS_KEY, JSON.stringify(cached));
  } catch {
    /* quota / private mode */
  }
  setVoiceCatalogPrefs({ tts: cached.autoTtsModel, asr: cached.autoAsrModel });
  emit();
  return cached;
}

export function voicePrefsAutoTts(prefs: VoicePrefs = loadVoicePrefs()): boolean {
  return prefs.autoTtsModel !== VOICE_OFF;
}

export function subscribeVoicePrefs(listener: () => void): () => void {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

export function resetVoicePrefsCache() {
  cached = null;
}
