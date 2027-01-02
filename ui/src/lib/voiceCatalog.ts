export const VOICE_OFF = "off";

export const TTS_CATALOG_IDS = ["mili-tts", "zhima-tts", "lvdou-tts"] as const;
export const ASR_CATALOG_IDS = ["sensevoice-small"] as const;

export type TtsCatalogId = (typeof TTS_CATALOG_IDS)[number];
export type AsrCatalogId = (typeof ASR_CATALOG_IDS)[number];

const TTS_SET = new Set<string>(TTS_CATALOG_IDS);
const ASR_SET = new Set<string>(ASR_CATALOG_IDS);

export function isTtsCatalogId(value: string): value is TtsCatalogId {
  return TTS_SET.has(value);
}

export function isAsrCatalogId(value: string): value is AsrCatalogId {
  return ASR_SET.has(value);
}

function normalizeCatalogId(value: string | null | undefined, allowed: Set<string>): string {
  const id = (value || "").trim();
  if (!id || id === VOICE_OFF || id === "none" || id === "false") return VOICE_OFF;
  return allowed.has(id) ? id : VOICE_OFF;
}

export function normalizeTtsCatalogId(value: string | null | undefined): string {
  return normalizeCatalogId(value, TTS_SET);
}

export function normalizeAsrCatalogId(value: string | null | undefined): string {
  return normalizeCatalogId(value, ASR_SET);
}

const MILI_VOICES = ["suqing", "linxi", "luchuan"] as const;
const ZHIMA_VOICES = ["zhima"] as const;
const LVDOU_VOICES = [
  "lvdou",
  "robot",
  "child",
  "uncle",
  "elf",
  "drama",
  "cold",
  "crowd",
] as const;

export function voicesForTtsCatalog(id: string | null | undefined): readonly string[] {
  if (id === "zhima-tts") return ZHIMA_VOICES;
  if (id === "lvdou-tts") return LVDOU_VOICES;
  if (id === "mili-tts") return MILI_VOICES;
  return [];
}

export function defaultVoiceForTtsCatalog(id: string | null | undefined): string | undefined {
  if (id === "zhima-tts") return "zhima";
  if (id === "lvdou-tts") return "lvdou";
  if (id === "mili-tts") return "suqing";
  return undefined;
}

/** Voice to send on Speak: keep the user's pick when it belongs to the target engine. */
export function speakVoiceForCatalog(
  catalogId: string | null | undefined,
  storedVoice?: string | null,
): string | undefined {
  const stored = (storedVoice || "").trim();
  const catalog = normalizeTtsCatalogId(catalogId);
  if (catalog === VOICE_OFF) return stored || undefined;
  const allowed = voicesForTtsCatalog(catalog);
  if (stored && allowed.includes(stored)) return stored;
  return defaultVoiceForTtsCatalog(catalog);
}

let preferredTts = VOICE_OFF;
let preferredAsr = VOICE_OFF;

export function setVoiceCatalogPrefs(prefs: { tts?: string | null; asr?: string | null }) {
  if (prefs.tts !== undefined) preferredTts = normalizeTtsCatalogId(prefs.tts);
  if (prefs.asr !== undefined) preferredAsr = normalizeAsrCatalogId(prefs.asr);
}

export function preferredTtsCatalogId(): string {
  return preferredTts;
}

export function preferredAsrCatalogId(): string {
  return preferredAsr;
}
