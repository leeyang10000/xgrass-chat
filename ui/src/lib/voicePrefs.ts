import {
  normalizeAsrCatalogId,
  normalizeTtsCatalogId,
  resolveAsrCatalogId,
  resolveTtsCatalogId,
  VOICE_OFF,
} from "./voiceCatalog.ts";

export const VOICE_PREFS_KEY = "xgrass.voicePrefs";

export type VoicePrefs = {
  autoTts: boolean;
  ttsModel: string;
  autoAsr: boolean;
  asrModel: string;
  autoAsrSend: boolean;
};

export const DEFAULT_VOICE_PREFS: VoicePrefs = {
  autoTts: false,
  ttsModel: resolveTtsCatalogId(undefined),
  autoAsr: false,
  asrModel: resolveAsrCatalogId(undefined),
  autoAsrSend: false,
};

const listeners = new Set<() => void>();
let cached: VoicePrefs | null = null;

function emit() {
  for (const listener of listeners) listener();
}

export function normalizeVoicePrefs(value: unknown): VoicePrefs {
  const raw = value && typeof value === "object" ? (value as Record<string, unknown>) : {};
  // Older builds stored one id per engine, where "off" disabled auto mode.
  const legacyTts = normalizeTtsCatalogId(typeof raw.autoTtsModel === "string" ? raw.autoTtsModel : undefined);
  const legacyAsr = normalizeAsrCatalogId(typeof raw.autoAsrModel === "string" ? raw.autoAsrModel : undefined);
  return {
    autoTts: typeof raw.autoTts === "boolean" ? raw.autoTts : legacyTts !== VOICE_OFF,
    ttsModel: resolveTtsCatalogId(raw.ttsModel ?? legacyTts),
    autoAsr: typeof raw.autoAsr === "boolean" ? raw.autoAsr : legacyAsr !== VOICE_OFF,
    asrModel: resolveAsrCatalogId(raw.asrModel ?? legacyAsr),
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
  if (!cached) cached = readStored();
  return cached;
}

export function saveVoicePrefs(prefs: VoicePrefs): VoicePrefs {
  cached = normalizeVoicePrefs(prefs);
  try {
    localStorage.setItem(VOICE_PREFS_KEY, JSON.stringify(cached));
  } catch {
    /* quota / private mode */
  }
  emit();
  return cached;
}

export function voicePrefsAutoTts(prefs: VoicePrefs = loadVoicePrefs()): boolean {
  return prefs.autoTts;
}

/** Engines to start after a settings change: newly enabled, or switched while enabled. */
export function voiceModelsToStart(prev: VoicePrefs, next: VoicePrefs): { tts: boolean; asr: boolean } {
  return {
    tts: next.autoTts && (!prev.autoTts || prev.ttsModel !== next.ttsModel),
    asr: next.autoAsr && (!prev.autoAsr || prev.asrModel !== next.asrModel),
  };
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
