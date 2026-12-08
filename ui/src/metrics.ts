import type { AssistantMetrics } from "./types";

/** The timing/usage fields carried by a `context` chat event. */
export interface ContextUsage {
  input_tokens?: number;
  output_tokens?: number;
  first_token_ms?: number;
  decode_ms?: number;
}

function nonNegative(value: number | undefined): number {
  if (typeof value !== "number" || !Number.isFinite(value)) return 0;
  return Math.max(0, Math.round(value));
}

/** Whether a usage note carries any number worth folding into metrics. */
export function hasContextUsage(event: ContextUsage): boolean {
  return (
    typeof event.input_tokens === "number" ||
    typeof event.output_tokens === "number" ||
    typeof event.first_token_ms === "number" ||
    typeof event.decode_ms === "number"
  );
}

/**
 * Fold one `Done` usage note into the turn's metrics. Tokens and decode time
 * accumulate over every LLM call in the turn; only the first call's TTFT is
 * kept because that is the round's time-to-first-token.
 */
export function addContextUsage(
  current: AssistantMetrics | undefined,
  event: ContextUsage,
): AssistantMetrics {
  const next: AssistantMetrics = {
    inputTokens: (current?.inputTokens ?? 0) + nonNegative(event.input_tokens),
    outputTokens: (current?.outputTokens ?? 0) + nonNegative(event.output_tokens),
  };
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

/** `16274` becomes `16,274`; the screenshot uses plain thousands separators. */
export function formatTokenCount(value: number): string {
  return String(nonNegative(value)).replace(/\B(?=(\d{3})+(?!\d))/g, ",");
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
 * The metric segments shown on the expanded line, matching the screenshot:
 * `输入 … · 输出 … · 总计 … · 首 token … · 解码耗时 … · 续写 … t/s`.
 * Timing parts are omitted when a reloaded transcript only has tokens.
 */
export function metricParts(metrics: AssistantMetrics): string[] {
  const parts: string[] = [];
  const total = metrics.inputTokens + metrics.outputTokens;
  if (total > 0) {
    parts.push(`输入 ${formatTokenCount(metrics.inputTokens)}`);
    parts.push(`输出 ${formatTokenCount(metrics.outputTokens)}`);
    parts.push(`总计 ${formatTokenCount(total)}`);
  }
  if (typeof metrics.firstTokenMs === "number") {
    parts.push(`首 token ${formatMetricsDuration(metrics.firstTokenMs)}`);
  }
  if (typeof metrics.decodeMs === "number") {
    parts.push(`解码耗时 ${formatMetricsDuration(metrics.decodeMs)}`);
    if (metrics.decodeMs > 0 && metrics.outputTokens > 0) {
      const rate = Math.round(metrics.outputTokens / (metrics.decodeMs / 1000));
      parts.push(`续写 ${rate} t/s`);
    }
  }
  return parts;
}

export function hasMetrics(metrics: AssistantMetrics | undefined): boolean {
  return Boolean(metrics && metricParts(metrics).length > 0);
}
