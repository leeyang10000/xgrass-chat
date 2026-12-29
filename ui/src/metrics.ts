import type { AssistantMetrics } from "./types";

/**
 * The usage fields carried by a `context`/`done` chat event. Buckets mirror
 * the harness `TokenUsage`: `input_tokens` is already the uncached remainder,
 * so it must not have the cache buckets subtracted again.
 */
export interface ContextUsage {
  input_tokens?: number;
  cache_read_tokens?: number;
  cache_write_tokens?: number;
  total_tokens?: number;
  output_tokens?: number;
  provider?: string;
  model?: string;
  first_token_ms?: number;
  decode_ms?: number;
}

function nonNegative(value: number | undefined): number {
  if (typeof value !== "number" || !Number.isFinite(value)) return 0;
  return Math.max(0, Math.round(value));
}

/** Billed prompt tokens: the three disjoint prompt-side buckets. */
export function billedInputTokens(metrics: AssistantMetrics): number {
  return (
    nonNegative(metrics.inputTokens) +
    nonNegative(metrics.cacheReadTokens) +
    nonNegative(metrics.cacheWriteTokens)
  );
}

/** Billed total, preferring the provider's total and falling back to buckets. */
export function metricsTotalTokens(metrics: AssistantMetrics): number {
  if (typeof metrics.totalTokens === "number") return nonNegative(metrics.totalTokens);
  return billedInputTokens(metrics) + nonNegative(metrics.outputTokens);
}

/** Whether a usage note carries any number worth folding into metrics.
 * Provider/model alone is not usage — a Done that only names the route must
 * not stamp a 0-token chip. */
export function hasContextUsage(event: ContextUsage): boolean {
  return (
    typeof event.input_tokens === "number" ||
    typeof event.cache_read_tokens === "number" ||
    typeof event.cache_write_tokens === "number" ||
    typeof event.total_tokens === "number" ||
    typeof event.output_tokens === "number" ||
    typeof event.first_token_ms === "number" ||
    typeof event.decode_ms === "number"
  );
}

function eventTotalTokens(event: ContextUsage): number {
  if (typeof event.total_tokens === "number") return nonNegative(event.total_tokens);
  return (
    nonNegative(event.input_tokens) +
    nonNegative(event.cache_read_tokens) +
    nonNegative(event.cache_write_tokens) +
    nonNegative(event.output_tokens)
  );
}

/**
 * Fold one `context` usage note into the turn's metrics. Tokens and decode
 * time accumulate over every LLM call in the turn; only the first call's TTFT
 * is kept because that is the round's time-to-first-token.
 */
export function addContextUsage(
  current: AssistantMetrics | undefined,
  event: ContextUsage,
): AssistantMetrics {
  const next: AssistantMetrics = {
    inputTokens: (current?.inputTokens ?? 0) + nonNegative(event.input_tokens),
    outputTokens: (current?.outputTokens ?? 0) + nonNegative(event.output_tokens),
    cacheReadTokens:
      (current?.cacheReadTokens ?? 0) + nonNegative(event.cache_read_tokens),
    cacheWriteTokens:
      (current?.cacheWriteTokens ?? 0) + nonNegative(event.cache_write_tokens),
    totalTokens: (current ? metricsTotalTokens(current) : 0) + eventTotalTokens(event),
  };
  const provider = current?.provider ?? event.provider;
  if (provider !== undefined) next.provider = provider;
  const model = current?.model ?? event.model;
  if (model !== undefined) next.model = model;
  if (typeof current?.firstTokenMs === "number") {
    next.firstTokenMs = current.firstTokenMs;
  } else if (typeof event.first_token_ms === "number") {
    next.firstTokenMs = nonNegative(event.first_token_ms);
  }
  if (typeof current?.decodeMs === "number") {
    next.decodeMs = current.decodeMs;
  }
  if (typeof event.decode_ms === "number") {
    next.decodeMs = (next.decodeMs ?? 0) + nonNegative(event.decode_ms);
  }
  return next;
}

/** `16274` becomes `16,274`: the exact token reading in the popover. */
export function formatExactTokens(value: number): string {
  return String(nonNegative(value)).replace(/\B(?=(\d{3})+(?!\d))/g, ",");
}

/**
 * Compact token count for the chip: `517` / `12.2K` / `517K` / `1.2M`.
 * Below 100 the scaled value keeps one decimal; from 100 it rounds whole.
 */
export function formatCompactTokens(value: number): string {
  const count = nonNegative(value);
  const scaled = (candidate: number): string =>
    candidate >= 100
      ? String(Math.round(candidate))
      : String(Math.round(candidate * 10) / 10);
  if (count < 1_000) return String(count);
  if (count < 1_000_000) return `${scaled(count / 1_000)}K`;
  return `${scaled(count / 1_000_000)}M`;
}

/**
 * A duration in milliseconds. Under a second stays in `ms` (`198 ms`); from a
 * second up it becomes seconds with two decimals (`1.97 s`).
 */
export function formatMetricsDuration(milliseconds: number): string {
  const rounded = nonNegative(milliseconds);
  if (rounded < 1000) return `${rounded} ms`;
  return `${(rounded / 1000).toFixed(2)} s`;
}

/**
 * Wall-clock time converted into compact `d` / `h` / `m` / `s` units.
 * Sub-second stays in `ms`; zero units are omitted (`2h`, `1m 5s`).
 */
export function formatWallDuration(milliseconds: number): string {
  const rounded = nonNegative(milliseconds);
  if (rounded < 1000) return `${rounded}ms`;
  let remaining = Math.round(rounded / 1000);
  const days = Math.floor(remaining / 86_400);
  remaining %= 86_400;
  const hours = Math.floor(remaining / 3_600);
  remaining %= 3_600;
  const minutes = Math.floor(remaining / 60);
  const seconds = remaining % 60;
  const parts: string[] = [];
  if (days) parts.push(`${days}d`);
  if (hours) parts.push(`${hours}h`);
  if (minutes) parts.push(`${minutes}m`);
  if (seconds || parts.length === 0) parts.push(`${seconds}s`);
  return parts.join(" ");
}

/** Round a cache-read ratio to exact percentage units, ties rounded up. */
function roundedPercentUnits(
  cacheReadTokens: number,
  denominator: number,
  decimalPlaces: 0 | 1,
): number {
  const unitsPerPercent = decimalPlaces === 0 ? 1 : 10;
  const scale = unitsPerPercent * 100;
  const doubledScale = scale * 2;
  const denominatorQuotient = Math.floor(denominator / doubledScale);
  const denominatorRemainder = denominator % doubledScale;
  let lower = 0;
  let upper = scale;
  while (lower < upper) {
    const candidate = Math.floor((lower + upper + 1) / 2);
    const factor = candidate * 2 - 1;
    const threshold =
      factor * denominatorQuotient +
      Math.ceil((factor * denominatorRemainder) / doubledScale);
    if (cacheReadTokens >= threshold) lower = candidate;
    else upper = candidate - 1;
  }
  return lower;
}

function displayPercentUnits(units: number, decimalPlaces: 0 | 1): string {
  if (decimalPlaces === 0) return String(units);
  const whole = Math.floor(units / 10);
  const tenths = units % 10;
  return tenths === 0 ? String(whole) : `${whole}.${tenths}`;
}

/**
 * Cache-hit share without rounding a partial hit to 100%. `promptTokens` is
 * the billed prompt denominator; a zero denominator returns null so the row
 * can be skipped.
 */
export function formatCacheHitPercent(
  cacheReadTokens: number,
  promptTokens: number,
  decimalPlaces: 0 | 1 = 0,
): string | null {
  const cacheRead = nonNegative(cacheReadTokens);
  const prompt = nonNegative(promptTokens);
  if (prompt === 0) return null;
  const missedInputTokens = prompt - cacheRead;
  if (missedInputTokens === 0) return "100";

  const roundedUnits = roundedPercentUnits(cacheRead, prompt, decimalPlaces);
  const fullHitUnits = decimalPlaces === 0 ? 100 : 1_000;
  if (roundedUnits < fullHitUnits) return displayPercentUnits(roundedUnits, decimalPlaces);

  let distinguishingPlaces = 1;
  let scaledDoubleGap = missedInputTokens * 200;
  const denominatorTens = Math.floor(prompt / 10);
  while (scaledDoubleGap <= denominatorTens) {
    scaledDoubleGap *= 10;
    distinguishingPlaces += 1;
  }
  const denominatorOnes = prompt % 10;
  let roundedLoss = 5;
  for (let loss = 1; loss < 5; loss += 1) {
    const factor = loss * 2 + 1;
    const threshold = factor * denominatorTens + Math.floor((factor * denominatorOnes) / 10);
    if (scaledDoubleGap <= threshold) {
      roundedLoss = loss;
      break;
    }
  }
  return `99.${"9".repeat(distinguishingPlaces - 1)}${10 - roundedLoss}`;
}

/**
 * Generation speed. From 10 t/s the chip rounds whole (`153 t/s`); below that
 * one decimal is kept so a slow stream is not hidden by rounding.
 */
export function formatTokensPerSecond(tokensPerSecond: number): string {
  if (!Number.isFinite(tokensPerSecond) || tokensPerSecond <= 0) return "0";
  return tokensPerSecond >= 10
    ? String(Math.round(tokensPerSecond))
    : String(Math.round(tokensPerSecond * 10) / 10);
}

/** A zeroed usage row so a settled turn can always render the chip. */
export const EMPTY_METRICS: AssistantMetrics = {
  inputTokens: 0,
  outputTokens: 0,
  cacheReadTokens: 0,
  cacheWriteTokens: 0,
  totalTokens: 0,
};

/** Whether the row has any usage or timing worth showing. */
export function hasMetrics(metrics: AssistantMetrics | undefined): boolean {
  if (!metrics) return false;
  return (
    metricsTotalTokens(metrics) > 0 ||
    nonNegative(metrics.outputTokens) > 0 ||
    typeof metrics.firstTokenMs === "number" ||
    typeof metrics.decodeMs === "number"
  );
}
