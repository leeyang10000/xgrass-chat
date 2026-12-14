/**
 * Reasoning-effort declarations on a custom or materialized model row.
 *
 * The backend stores `reasoningEfforts` as `false` (no reasoning) or a dict of
 * picker level to wire spelling. These helpers keep the editor and the save
 * validation on the same rules as `crates/xgrass-core/src/reasoning.rs`.
 */
import type { ProviderModel } from "../../types";
import type { Translator } from "../../locale/translate";
import { catalogModel } from "./providerCatalog.ts";

/**
 * Levels a custom model editor offers, in escalation order. Same vocabulary as
 * DSH and the Rust `THINKING_LEVELS`.
 */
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

/**
 * The set the switch starts with for a custom row. Same as DSH
 * `INITIAL_LEVELS`: Off is not seeded, because adding it would mean the model
 * can turn reasoning off.
 */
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

/** Whether the stored declaration force-disables reasoning. */
export function isReasoningDisabled(
  value: ProviderModel["reasoningEfforts"],
): boolean {
  return value === false;
}

/**
 * A catalog model's built-in reasoning levels as editor entries.
 *
 * A level without a wire spelling of its own sends its id; `off` sends nothing
 * unless the catalog names a value for it.
 * @param providerId - provider route id.
 * @param modelId - model id.
 * @returns the built-in levels, or `undefined` when the catalog declares none.
 */
export function catalogReasoningEntries(
  providerId: string,
  modelId: string,
): ReasoningEntries | undefined {
  const reasoning = catalogModel(providerId, modelId.trim())?.reasoning;
  if (!reasoning || reasoning.efforts.length === 0) return undefined;
  return reasoning.efforts.map((effort) => [
    effort.id,
    effort.wire ?? defaultValue(effort.id),
  ]);
}

/** Picker labels for the seven levels, mirroring `reasoning::level_name`. */
const LEVEL_LABELS: Record<string, string> = {
  off: "Off",
  minimal: "Minimal",
  low: "Low",
  medium: "Medium",
  high: "High",
  xhigh: "XHigh",
  max: "Max",
};

/** One selectable level on a model row. */
export interface EffortOption {
  id: string;
  name: string;
}

/**
 * A stored model row's selectable levels: its own declaration when it has one,
 * otherwise the built-in catalog's. A row that force-disables reasoning offers
 * none.
 * @param providerId - provider route id.
 * @param model - the resolved model row.
 * @returns the picker levels in declaration order.
 */
export function modelEffortOptions(
  providerId: string,
  model: ProviderModel,
): EffortOption[] {
  if (isReasoningDisabled(model.reasoningEfforts)) return [];
  const entries =
    readEntries(model.reasoningEfforts) ?? catalogReasoningEntries(providerId, model.id);
  if (!entries) return [];
  const catalog =
    catalogModel(providerId, model.id.trim())?.reasoning?.efforts ?? [];
  return entries.map(([id]) => ({
    id,
    name: catalog.find((effort) => effort.id === id)?.name ?? LEVEL_LABELS[id] ?? id,
  }));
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
