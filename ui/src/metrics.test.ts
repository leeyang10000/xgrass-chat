import test from "node:test";
import assert from "node:assert/strict";
import {
  addContextUsage,
  billedInputTokens,
  formatCacheHitPercent,
  formatCompactTokens,
  formatExactTokens,
  formatMetricsDuration,
  formatTokensPerSecond,
  formatWallDuration,
  hasContextUsage,
  hasMetrics,
  metricsTotalTokens,
} from "./metrics.ts";

test("exact token counts use thousands separators", () => {
  assert.equal(formatExactTokens(16274), "16,274");
  assert.equal(formatExactTokens(302), "302");
  assert.equal(formatExactTokens(0), "0");
});

test("compact chip counts follow the harness scale", () => {
  assert.equal(formatCompactTokens(517), "517");
  assert.equal(formatCompactTokens(1000), "1K");
  assert.equal(formatCompactTokens(12_200), "12.2K");
  assert.equal(formatCompactTokens(58_319), "58.3K");
  assert.equal(formatCompactTokens(517_000), "517K");
  assert.equal(formatCompactTokens(1_200_000), "1.2M");
});

test("durations stay in milliseconds until one second", () => {
  assert.equal(formatMetricsDuration(198), "198 ms");
  assert.equal(formatMetricsDuration(999), "999 ms");
  assert.equal(formatMetricsDuration(1000), "1.00 s");
  assert.equal(formatMetricsDuration(1970), "1.97 s");
});

test("wall duration converts into compact d h m s units", () => {
  assert.equal(formatWallDuration(198), "198ms");
  assert.equal(formatWallDuration(999), "999ms");
  assert.equal(formatWallDuration(1000), "1s");
  assert.equal(formatWallDuration(3230), "3s");
  assert.equal(formatWallDuration(65_000), "1m 5s");
  assert.equal(formatWallDuration(3_600_000), "1h");
  assert.equal(formatWallDuration(3_723_000), "1h 2m 3s");
  assert.equal(formatWallDuration(7_200_000), "2h");
  assert.equal(formatWallDuration(86_400_000), "1d");
  assert.equal(formatWallDuration(90_061_000), "1d 1h 1m 1s");
});

test("cache hit percent never rounds a partial hit to 100", () => {
  assert.equal(formatCacheHitPercent(40, 100), "40");
  assert.equal(formatCacheHitPercent(0, 100), "0");
  assert.equal(formatCacheHitPercent(100, 100), "100");
  assert.equal(formatCacheHitPercent(999, 1000), "99.9");
  assert.equal(formatCacheHitPercent(9999, 10_000), "99.99");
  assert.equal(formatCacheHitPercent(0, 0), null);
});

test("generation speed rounds whole from 10 t/s", () => {
  assert.equal(formatTokensPerSecond(153.2), "153");
  assert.equal(formatTokensPerSecond(9.94), "9.9");
  assert.equal(formatTokensPerSecond(10), "10");
  assert.equal(formatTokensPerSecond(0), "0");
});

test("usage buckets accumulate without subtracting cache twice", () => {
  let metrics = addContextUsage(undefined, {
    input_tokens: 50,
    cache_read_tokens: 40,
    cache_write_tokens: 10,
    total_tokens: 120,
    output_tokens: 20,
    provider: "deepseek",
    model: "deepseek-chat",
    first_token_ms: 150,
    decode_ms: 400,
  });
  metrics = addContextUsage(metrics, {
    input_tokens: 5,
    cache_read_tokens: 6,
    cache_write_tokens: 7,
    total_tokens: 26,
    output_tokens: 8,
    first_token_ms: 90,
    decode_ms: 600,
  });
  assert.equal(metrics.inputTokens, 55);
  assert.equal(metrics.cacheReadTokens, 46);
  assert.equal(metrics.cacheWriteTokens, 17);
  assert.equal(metrics.outputTokens, 28);
  assert.equal(metrics.totalTokens, 146);
  assert.equal(metrics.firstTokenMs, 150);
  assert.equal(metrics.decodeMs, 1000);
  assert.equal(metrics.provider, "deepseek");
  assert.equal(metrics.model, "deepseek-chat");
  assert.equal(billedInputTokens(metrics), 118);
  assert.equal(metricsTotalTokens(metrics), 146);
  assert.equal(hasMetrics(metrics), true);
});

test("a missing total falls back to the sum of the buckets", () => {
  const metrics = addContextUsage(undefined, {
    input_tokens: 10,
    cache_read_tokens: 5,
    cache_write_tokens: 2,
    output_tokens: 3,
  });
  assert.equal(metrics.totalTokens, 20);
  assert.equal(metricsTotalTokens(metrics), 20);
});

test("reloaded history keeps totals but has no timing", () => {
  const metrics = {
    inputTokens: 16_274,
    outputTokens: 302,
    cacheReadTokens: 1_200,
    cacheWriteTokens: 30,
    totalTokens: 17_806,
  };
  assert.equal(hasMetrics(metrics), true);
  assert.equal(billedInputTokens(metrics), 17_504);
  assert.equal(metricsTotalTokens(metrics), 17_806);
  assert.equal(metrics.firstTokenMs, undefined);
  assert.equal(hasMetrics(undefined), false);
});

test("a call without text contributes no timing", () => {
  const metrics = addContextUsage(undefined, { input_tokens: 12, output_tokens: 3 });
  assert.equal(metrics.firstTokenMs, undefined);
  assert.equal(metrics.decodeMs, undefined);
  assert.equal(metrics.totalTokens, 15);
});

test("hasContextUsage is true when any usage field is present", () => {
  assert.equal(hasContextUsage({}), false);
  assert.equal(hasContextUsage({ input_tokens: 0 }), true);
  assert.equal(hasContextUsage({ cache_read_tokens: 0 }), true);
  assert.equal(hasContextUsage({ first_token_ms: 198 }), true);
  assert.equal(hasContextUsage({ provider: "deepseek" }), false);
  assert.equal(hasContextUsage({ model: "deepseek-chat" }), false);
});
