import test from "node:test";
import assert from "node:assert/strict";
import { formatCacheHitPercent, formatTokensPerSecond } from "./metrics.ts";
import {
  EMPTY_LIVE_STREAM,
  EMPTY_SESSION_STATS,
  clearLiveMeter,
  estimateTokensFromText,
  foldDoneStats,
  foldSessionStats,
  hasActivityStats,
  hasContextBreakdown,
  hasUsageStats,
  normalizeSessionStats,
  pushLiveDelta,
  settleLiveMeter,
  statsBilledInput,
  statsContextRows,
  statsContextSegments,
  statsFirstTokenMs,
  statsLiveTokensPerSecond,
  statsLiveTotalTokens,
  statsOccupancyPercent,
  statsTokensPerSecond,
  statsTotalTokens,
} from "./session-stats.ts";
import type { ChatEvent } from "./types.ts";

function fold(events: ChatEvent[]) {
  return events.reduce(foldSessionStats, EMPTY_SESSION_STATS);
}

test("turns are distinct across turn-start and step-start", () => {
  const stats = fold([
    { type: "turn-start", turn: 1 },
    { type: "step-start", turn: 1, step: 1 },
    { type: "step-start", turn: 1, step: 2 },
    { type: "turn-start", turn: 2 },
    { type: "step-start", turn: 2, step: 1 },
  ]);
  assert.equal(stats.turns, 2);
  assert.equal(stats.steps, 3);
});

test("usage buckets, timing and token speed fold over the session", () => {
  const stats = fold([
    {
      type: "context",
      input_tokens: 100,
      cache_read_tokens: 50,
      cache_write_tokens: 10,
      output_tokens: 20,
      context_window: 128000,
    },
    {
      type: "context",
      first_token_ms: 120,
      decode_ms: 500,
      duration_ms: 900,
    },
    {
      type: "context",
      input_tokens: 30,
      cache_read_tokens: 70,
      output_tokens: 40,
    },
    {
      type: "context",
      first_token_ms: 80,
      decode_ms: 250,
      duration_ms: 400,
    },
  ]);

  assert.equal(stats.inputTokens, 130);
  assert.equal(stats.cacheReadTokens, 120);
  assert.equal(stats.cacheWriteTokens, 10);
  assert.equal(stats.outputTokens, 60);
  assert.equal(statsBilledInput(stats), 260);
  assert.equal(statsTotalTokens(stats), 320);
  assert.equal(formatCacheHitPercent(stats.cacheReadTokens, statsBilledInput(stats)), "46");
  assert.equal(stats.decodeMs, 750);
  assert.equal(stats.decodeTokens, 60);
  assert.equal(statsTokensPerSecond(stats), 80);
  assert.equal(formatTokensPerSecond(statsTokensPerSecond(stats)!), "80");
  assert.equal(stats.llmMs, 1300);
  assert.equal(stats.ttftMs, 200);
  assert.equal(stats.ttftSteps, 2);
  assert.equal(statsFirstTokenMs(stats), 100);
  assert.equal(stats.pressureTokens, 100);
  assert.equal(stats.contextWindow, 128000);
});

test("timing before usage still credits decode tokens", () => {
  const stats = fold([
    { type: "context", first_token_ms: 200, decode_ms: 1000 },
    { type: "context", input_tokens: 10, output_tokens: 50, context_window: 2000 },
  ]);
  assert.equal(stats.decodeMs, 1000);
  assert.equal(stats.decodeTokens, 50);
  assert.equal(statsTokensPerSecond(stats), 50);
});

test("a timing-only context still advances decode speed", () => {
  const stats = fold([
    { type: "context", input_tokens: 10, output_tokens: 50, context_window: 2000 },
    { type: "context", first_token_ms: 200, decode_ms: 1000 },
  ]);
  assert.equal(stats.decodeMs, 1000);
  assert.equal(stats.decodeTokens, 50);
  assert.equal(statsTokensPerSecond(stats), 50);
  assert.equal(formatTokensPerSecond(statsTokensPerSecond(stats)!), "50");
});

test("done is a fallback that cannot double-bill folded usage", () => {
  const fallback = foldDoneStats(
    EMPTY_SESSION_STATS,
    {
      type: "done",
      input_tokens: 80,
      cache_read_tokens: 20,
      output_tokens: 30,
      context_window: 128000,
      pressure_tokens: 100,
    },
    false,
  );
  assert.equal(statsBilledInput(fallback), 100);
  assert.equal(fallback.outputTokens, 30);
  assert.equal(statsOccupancyPercent(fallback), 0);

  const already = foldDoneStats(fallback, { type: "done", input_tokens: 999 }, true);
  assert.equal(already.inputTokens, 80);
  assert.equal(already.outputTokens, 30);

  const fromDone = foldDoneStats(
    EMPTY_SESSION_STATS,
    { type: "done", output_tokens: 40, decode_ms: 800, first_token_ms: 100 },
    false,
  );
  assert.equal(fromDone.decodeMs, 800);
  assert.equal(fromDone.decodeTokens, 40);
  assert.equal(statsTokensPerSecond(fromDone), 50);
});

test("empty stats hide the dock pills until a step or token arrives", () => {
  assert.equal(hasActivityStats(EMPTY_SESSION_STATS), false);
  assert.equal(hasUsageStats(EMPTY_SESSION_STATS), false);
  assert.equal(statsOccupancyPercent(EMPTY_SESSION_STATS), null);
  assert.equal(hasActivityStats({ ...EMPTY_SESSION_STATS, steps: 1, turns: 1 }), true);
  assert.equal(hasUsageStats({ ...EMPTY_SESSION_STATS, outputTokens: 8 }), true);
});

test("occupancy rounds, caps at 100 and waits for both sides", () => {
  assert.equal(statsOccupancyPercent(EMPTY_SESSION_STATS), null);
  assert.equal(
    statsOccupancyPercent({ ...EMPTY_SESSION_STATS, pressureTokens: 2560, contextWindow: 128000 }),
    2,
  );
  assert.equal(
    statsOccupancyPercent({ ...EMPTY_SESSION_STATS, pressureTokens: 400_000, contextWindow: 128000 }),
    100,
  );
  assert.equal(
    statsOccupancyPercent({ ...EMPTY_SESSION_STATS, pressureTokens: 100 }),
    null,
  );
});

test("a seeded window still yields occupancy when later usage omits it", () => {
  const seeded = normalizeSessionStats({ contextWindow: 128000 });
  const stats = foldSessionStats(seeded, {
    type: "context",
    input_tokens: 67700,
    cache_read_tokens: 0,
    output_tokens: 40,
  });
  assert.equal(stats.contextWindow, 128000);
  assert.equal(stats.pressureTokens, 67700);
  assert.equal(statsOccupancyPercent(stats), 53);
});

test("context breakdown last-wins and lists every non-empty row", () => {
  const first = fold([
    {
      type: "context",
      system_tokens: 1600,
      tools_tokens: 8200,
      message_tokens: 100,
    },
  ]);
  assert.equal(hasContextBreakdown(first), true);
  assert.equal(first.systemTokens, 1600);
  assert.equal(first.toolsTokens, 8200);
  assert.equal(first.messageTokens, 100);
  assert.deepEqual(
    statsContextRows(first).map((row) => row.key),
    ["system", "tools", "messages"],
  );

  const next = foldSessionStats(first, {
    type: "context",
    system_tokens: 1700,
    tools_tokens: 8300,
    message_tokens: 7700,
    skills_tokens: 240,
    mcp_tokens: 510,
    subagent_tokens: 330,
  });
  assert.equal(next.systemTokens, 1700);
  assert.equal(next.toolsTokens, 8300);
  assert.equal(next.messageTokens, 7700);
  assert.equal(next.skillsTokens, 240);
  assert.equal(next.mcpTokens, 510);
  assert.equal(next.subagentTokens, 330);

  const occupancy = 51;
  const total = 1700 + 8300 + 7700 + 240 + 510 + 330;
  const rows = statsContextRows(next);
  assert.deepEqual(
    rows.map((row) => row.key),
    ["system", "tools", "skills", "mcp", "subagent", "messages"],
  );
  const segments = statsContextSegments(next, occupancy);
  assert.deepEqual(
    segments.map((segment) => segment.key),
    ["system", "tools", "skills", "mcp", "subagent", "messages"],
  );
  assert.equal(segments[0]?.width, (occupancy * 1700) / total);
  assert.equal(segments[1]?.width, (occupancy * 8300) / total);
  assert.equal(segments[2]?.width, (occupancy * 240) / total);
  assert.equal(segments[3]?.width, (occupancy * 510) / total);
  assert.equal(segments[4]?.width, (occupancy * 330) / total);
  assert.equal(segments[5]?.width, (occupancy * 7700) / total);

  assert.deepEqual(statsContextSegments(EMPTY_SESSION_STATS, 51), [
    { key: "fill", width: 51 },
  ]);
  assert.deepEqual(statsContextSegments(next, 0), []);
});

test("live meter estimates tokens and TPS while a call is still streaming", () => {
  const seeded = fold([
    { type: "context", output_tokens: 40 },
    { type: "context", decode_ms: 1000 },
  ]);
  let live = EMPTY_LIVE_STREAM;
  live = { ...live, meter: pushLiveDelta(live.meter, "abcdabcd", 1_000) };
  assert.equal(live.meter.tokens, 2);
  assert.equal(statsLiveTotalTokens(seeded, live), 42);
  assert.equal(statsLiveTokensPerSecond(seeded, live, 1_500), 42 / 1.5);

  live = settleLiveMeter(live);
  assert.equal(live.committed, 2);
  assert.equal(live.meter.tokens, 0);
  live = { ...live, meter: pushLiveDelta(live.meter, "efgh", 2_000) };
  live = clearLiveMeter(live);
  assert.equal(live.committed, 2);
  assert.equal(live.meter.tokens, 0);
});

test("CJK thinking is denser than four chars per token", () => {
  assert.equal(estimateTokensFromText("abcd"), 1);
  assert.ok(estimateTokensFromText("中文思考内容测试文字") > 4);
});
