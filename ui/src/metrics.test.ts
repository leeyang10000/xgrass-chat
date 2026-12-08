import test from "node:test";
import assert from "node:assert/strict";
import {
  addContextUsage,
  formatMetricsDuration,
  formatTokenCount,
  hasContextUsage,
  hasMetrics,
  metricParts,
} from "./metrics.ts";

test("token counts use thousands separators", () => {
  assert.equal(formatTokenCount(16274), "16,274");
  assert.equal(formatTokenCount(302), "302");
  assert.equal(formatTokenCount(0), "0");
});

test("durations stay in milliseconds until one second", () => {
  assert.equal(formatMetricsDuration(198), "198 ms");
  assert.equal(formatMetricsDuration(999), "999 ms");
  assert.equal(formatMetricsDuration(1000), "1.00 s");
  assert.equal(formatMetricsDuration(1970), "1.97 s");
});

test("the expanded line matches the screenshot", () => {
  const parts = metricParts({
    inputTokens: 16274,
    outputTokens: 302,
    firstTokenMs: 198,
    decodeMs: 1970,
  });
  assert.deepEqual(parts, [
    "输入 16,274",
    "输出 302",
    "总计 16,576",
    "首 token 198 ms",
    "解码耗时 1.97 s",
    "续写 153 t/s",
  ]);
});

test("calls accumulate decode while keeping the first TTFT", () => {
  let metrics = addContextUsage(undefined, {
    input_tokens: 100,
    output_tokens: 20,
    first_token_ms: 150,
    decode_ms: 400,
  });
  metrics = addContextUsage(metrics, {
    input_tokens: 200,
    output_tokens: 30,
    first_token_ms: 90,
    decode_ms: 600,
  });
  assert.deepEqual(metrics, {
    inputTokens: 300,
    outputTokens: 50,
    firstTokenMs: 150,
    decodeMs: 1000,
  });
  assert.equal(hasMetrics(metrics), true);
  assert.ok(metricParts(metrics).includes("续写 50 t/s"));
});

test("reloaded history shows usage but no timing parts", () => {
  const metrics = { inputTokens: 16274, outputTokens: 302 };
  assert.deepEqual(metricParts(metrics), ["输入 16,274", "输出 302", "总计 16,576"]);
  assert.equal(hasMetrics(metrics), true);
  assert.equal(hasMetrics(undefined), false);
});

test("a call without text contributes no timing", () => {
  const metrics = addContextUsage(undefined, { input_tokens: 12, output_tokens: 3 });
  assert.deepEqual(metrics, { inputTokens: 12, outputTokens: 3 });
  assert.ok(!metricParts(metrics).some((part) => part.startsWith("解码耗时")));
});

test("hasContextUsage is true when any usage field is present", () => {
  assert.equal(hasContextUsage({}), false);
  assert.equal(hasContextUsage({ input_tokens: 0 }), true);
  assert.equal(hasContextUsage({ first_token_ms: 198 }), true);
});
