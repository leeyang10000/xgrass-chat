/**
 * Reasoning-effort declarations on a custom or materialized model row.
 *
 * The backend stores `reasoningEfforts` as `false` (no reasoning) or a dict of
 * picker level to wire spelling. These helpers keep the editor and the save
 * validation on the same rules as `crates/xgrass-core/src/reasoning.rs`.
 */
import type { ProviderModel } from "../../types";
import type { Translator } from "../../locale/translate";

/** Every thinking level, in escalation order; mirrors the backend. */
export const THINKING_LEVELS = [
  "off",
  "minimal",
  "low",
  "medium",
  "high",
  "xhigh",
  "max",
] as const;

/** Levels a levels-only protocol accepts, each sent under its own name. */
const GOOGLE_LEVELS = new Set(["minimal", "low", "medium", "high", "xhigh"]);

/** Protocols that accept only their own level names as wire values. */
const LEVELS_ONLY_APIS = new Set(["google-generative-ai", "google-vertex"]);

/** The trio the switch starts with, matching DSH. */
export const INITIAL_REASONING_LEVELS = ["low", "medium", "high"] as const;

export type ReasoningEntries = Array<[string, string | null]>;

/** The wire value a level sends unless its row says otherwise. */
export function defaultValue(level: string): string | null {
  return level === "off" ? null : level;
}

/** Whether the backend would accept a stored value. */
export function acceptedValue(level: string, wire: unknown): boolean {
  return typeof wire === "string" ? wire.length > 0 : wire === null && level === "off";
}

/** Whether an entry is outside a levels-only protocol's accepted set. */
export function outsideLevels(level: string, wire: unknown): boolean {
  return !GOOGLE_LEVELS.has(level) || wire !== level;
}

/** Whether a protocol accepts only its own level names as wire values. */
export function levelsOnlyApi(api: string): boolean {
  return LEVELS_ONLY_APIS.has(api);
}

/** The declared entries, or `undefined` while inheriting / disabled. */
export function readEntries(
  value: ProviderModel["reasoningEfforts"],
): ReasoningEntries | undefined {
  if (value === undefined || value === false) return undefined;
  return Object.entries(value);
}

/**
 * Refuse a declaration the backend would refuse, so the card names the row
 * instead of failing at the write.
 * @returns an empty string when the row is accepted.
 */
export function validateReasoningEfforts(
  model: ProviderModel,
  api: string,
  t: Translator,
): string {
  const entries = readEntries(model.reasoningEfforts);
  if (entries === undefined) return "";
  if (levelsOnlyApi(api) && entries.some(([level, wire]) => outsideLevels(level, wire))) {
    return t("provider.reasoningLevelsOnly");
  }
  if (entries.some(([level, wire]) => !acceptedValue(level, wire))) {
    return t("provider.reasoningValueRequired");
  }
  if (!entries.some(([level]) => level !== "off")) {
    return t("provider.reasoningNeedsLevel");
  }
  return "";
}
