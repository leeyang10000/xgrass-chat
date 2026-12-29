import type { ProviderModel } from "../../types";

/** The model window assumed when no row, probe or catalog knows one. */
export const DEFAULT_CONTEXT_WINDOW = 262_144;
/** The global context-size default, in K tokens. */
export const DEFAULT_CONTEXT_SIZE_K = 262;
/** Matches the backend clamp in `normalize_context_size_k`. */
export const CONTEXT_SIZE_K_MIN = 8;
export const CONTEXT_SIZE_K_MAX = 1024;

export function clampContextSizeK(value: number): number {
  return Math.min(CONTEXT_SIZE_K_MAX, Math.max(CONTEXT_SIZE_K_MIN, Math.trunc(value)));
}

/** Compact token count for hints and candidate rows: 262,144 -> `262K`. */
export function formatTokenWindow(tokens: number): string {
  if (tokens >= 1_000_000 && tokens % 1_000_000 === 0) {
    return `${tokens / 1_000_000}M`;
  }
  return `${Math.round(tokens / 1_000)}K`;
}

/**
 * Keep a user-declared window across refetches and adopt a probe result when
 * the row has none. `contextWindow` therefore wins over `detectedContextWindow`
 * everywhere the backend resolves the effective window.
 */
export function adoptModelWindow(
  prior: ProviderModel | undefined,
  candidate: ProviderModel,
): Pick<ProviderModel, "contextWindow" | "detectedContextWindow"> {
  const contextWindow =
    prior?.contextWindow ??
    candidate.contextWindow ??
    candidate.detectedContextWindow;
  const detectedContextWindow =
    candidate.detectedContextWindow ?? prior?.detectedContextWindow;
  return {
    ...(contextWindow === undefined ? {} : { contextWindow }),
    ...(detectedContextWindow === undefined ? {} : { detectedContextWindow }),
  };
}
