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

export const DEFAULT_TTS_CATALOG_ID: TtsCatalogId = TTS_CATALOG_IDS[0];
export const DEFAULT_ASR_CATALOG_ID: AsrCatalogId = ASR_CATALOG_IDS[0];

/** Selected TTS model; unknown or legacy "off" values fall back to the default. */
export function resolveTtsCatalogId(value: unknown): string {
  const id = normalizeTtsCatalogId(typeof value === "string" ? value : undefined);
  return id === VOICE_OFF ? DEFAULT_TTS_CATALOG_ID : id;
}

export function resolveAsrCatalogId(value: unknown): string {
  const id = normalizeAsrCatalogId(typeof value === "string" ? value : undefined);
  return id === VOICE_OFF ? DEFAULT_ASR_CATALOG_ID : id;
}

type TtsEngineStatus = { engine?: string; loaded?: boolean; ready?: boolean };
type TtsHostStatus = TtsEngineStatus & { engines?: TtsEngineStatus[] };

/** Narrow host TTS status to one engine, so another loaded engine does not count. */
export function ttsStatusForCatalog<T extends TtsHostStatus>(status: T, catalogId: string): T {
  const usable = (item: TtsEngineStatus) =>
    item.engine === catalogId && (item.loaded === true || item.ready === true);
  const engines = Array.isArray(status.engines) ? status.engines : [];
  const ready = engines.length > 0 ? engines.some(usable) : usable(status);
  return { ...status, loaded: ready, ready };
}
