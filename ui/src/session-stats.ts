import type { ChatEvent, SessionStats } from "./types";

export const EMPTY_SESSION_STATS: SessionStats = {
  turns: 0,
  steps: 0,
  llmMs: 0,
  ttftMs: 0,
  ttftSteps: 0,
  decodeMs: 0,
  decodeTokens: 0,
  inputTokens: 0,
  cacheReadTokens: 0,
  cacheWriteTokens: 0,
  outputTokens: 0,
};

function nonNegative(value: unknown): number {
  if (typeof value !== "number" || !Number.isFinite(value)) return 0;
  return Math.max(0, Math.round(value));
}

function optionalNumber(value: unknown): number | undefined {
  return typeof value === "number" && Number.isFinite(value)
    ? Math.max(0, Math.round(value))
    : undefined;
}

type ContextEvent = Extract<ChatEvent, { type: "context" }> | Extract<ChatEvent, { type: "done" }>;

export function hasTokenUsage(event: ContextEvent): boolean {
  return (
    typeof event.input_tokens === "number" ||
    typeof event.cache_read_tokens === "number" ||
    typeof event.cache_write_tokens === "number" ||
    typeof event.total_tokens === "number" ||
    typeof event.output_tokens === "number"
  );
}

/** Count a turn at most once, whether `turn-start` or `step-start` saw it first. */
function foldTurn(current: SessionStats, turn: number): SessionStats {
  if (current.lastTurn === turn) return current;
  return { ...current, turns: current.turns + 1, lastTurn: turn };
}

function foldContext(
  current: SessionStats,
  event: ContextEvent,
  includeUsage: boolean,
  includeTiming: boolean,
): SessionStats {
  const next = { ...current };
  if (includeUsage && hasTokenUsage(event)) {
    next.inputTokens += nonNegative(event.input_tokens);
    next.cacheReadTokens += nonNegative(event.cache_read_tokens);
    next.cacheWriteTokens += nonNegative(event.cache_write_tokens);
    next.outputTokens += nonNegative(event.output_tokens);
    if (typeof event.output_tokens === "number") {
      const output = nonNegative(event.output_tokens);
      // Timing can land before usage; credit the decode window now so tok/s
      // is not stuck at zero until the next call.
      if (next.decodeMs > 0 && next.lastOutputTokens === undefined && output > 0) {
        next.decodeTokens += output;
      }
      next.lastOutputTokens = output;
    }
    next.pressureTokens =
      nonNegative(event.input_tokens) +
      nonNegative(event.cache_read_tokens) +
      nonNegative(event.cache_write_tokens);
  }
  if (includeTiming) {
    if (typeof event.first_token_ms === "number") {
      next.ttftMs += nonNegative(event.first_token_ms);
      next.ttftSteps += 1;
    }
    if (typeof event.decode_ms === "number") {
      next.decodeMs += nonNegative(event.decode_ms);
      // A timing-only note has no token fields; pair it with the usage note
      // that immediately preceded it.
      const tokens =
        typeof event.output_tokens === "number" && event.output_tokens > 0
          ? nonNegative(event.output_tokens)
          : next.lastOutputTokens ?? 0;
      next.decodeTokens += tokens;
    }
    if (typeof event.duration_ms === "number") {
      next.llmMs += nonNegative(event.duration_ms);
    }
  }
  const pressure = optionalNumber(event.pressure_tokens);
  if (pressure !== undefined) next.pressureTokens = pressure;
  const window = optionalNumber(event.context_window);
  if (window !== undefined) next.contextWindow = window;
  const system = optionalNumber(event.system_tokens);
  if (system !== undefined) next.systemTokens = system;
  const tools = optionalNumber(event.tools_tokens);
  if (tools !== undefined) next.toolsTokens = tools;
  const messages = optionalNumber(event.message_tokens);
  if (messages !== undefined) next.messageTokens = messages;
  const skills = optionalNumber(event.skills_tokens);
  if (skills !== undefined) next.skillsTokens = skills;
  const mcp = optionalNumber(event.mcp_tokens);
  if (mcp !== undefined) next.mcpTokens = mcp;
  const subagent = optionalNumber(event.subagent_tokens);
  if (subagent !== undefined) next.subagentTokens = subagent;
  return next;
}

/** Fold one live event (or history seed) into the session totals. */
export function foldSessionStats(
  current: SessionStats,
  event: ChatEvent,
): SessionStats {
  switch (event.type) {
    case "turn-start":
      return foldTurn(current, event.turn);
    case "step-start":
      return { ...foldTurn(current, event.turn), steps: current.steps + 1 };
    case "context":
      return foldContext(current, event, true, true);
    default:
      return current;
  }
}

/**
 * `done` is the run fallback for dropped `context` notes. The caller passes
 * whether any usage note was already folded so billed totals cannot double.
 * Occupancy fields from `done` always refresh.
 */
export function foldDoneStats(
  current: SessionStats,
  event: Extract<ChatEvent, { type: "done" }>,
  usageAlreadySeen: boolean,
): SessionStats {
  const includeTiming = current.decodeMs <= 0 && typeof event.decode_ms === "number";
  return foldContext(current, event, !usageAlreadySeen, includeTiming);
}

/** Activity pill is hidden until the first model step exists. */
export function hasActivityStats(stats: SessionStats): boolean {
  return stats.steps > 0;
}

/** Usage pill is hidden until any billed token has been counted. */
export function hasUsageStats(stats: SessionStats): boolean {
  return statsBilledInput(stats) > 0 || stats.outputTokens > 0;
}

/** Billed prompt size: the three disjoint input buckets. */
export function statsBilledInput(stats: SessionStats): number {
  return stats.inputTokens + stats.cacheReadTokens + stats.cacheWriteTokens;
}

/** Billed total: prompt buckets plus output. */
export function statsTotalTokens(stats: SessionStats): number {
  return statsBilledInput(stats) + stats.outputTokens;
}

/** Generation speed over session-wide decode time, or null until timed. */
export function statsTokensPerSecond(stats: SessionStats): number | null {
  if (stats.decodeMs <= 0 || stats.decodeTokens <= 0) return null;
  return stats.decodeTokens / (stats.decodeMs / 1000);
}

/** In-flight completion estimate until the official usage note arrives. */
export interface LiveStreamMeter {
  tokens: number;
  startedAt: number;
}

export const EMPTY_LIVE_METER: LiveStreamMeter = { tokens: 0, startedAt: 0 };

/** Live estimate plus tokens kept from calls that never sent usage. */
export interface LiveStreamState {
  meter: LiveStreamMeter;
  committed: number;
}

export const EMPTY_LIVE_STREAM: LiveStreamState = {
  meter: EMPTY_LIVE_METER,
  committed: 0,
};

/** CJK denser than 4 chars/token so thinking-only streams are not undercounted. */
export function estimateTokensFromText(text: string): number {
  if (!text) return 0;
  let cjk = 0;
  let other = 0;
  for (const ch of text) {
    const code = ch.codePointAt(0) ?? 0;
    if (
      (code >= 0x3400 && code <= 0x9fff) ||
      (code >= 0x3040 && code <= 0x30ff) ||
      (code >= 0xac00 && code <= 0xd7af) ||
      (code >= 0xf900 && code <= 0xfaff)
    ) {
      cjk += 1;
    } else if (code > 32) {
      other += 1;
    }
  }
  return Math.max(0, Math.round(cjk / 1.5 + other / 4));
}

export function pushLiveDelta(
  meter: LiveStreamMeter,
  text: string,
  now: number,
): LiveStreamMeter {
  const extra = estimateTokensFromText(text);
  if (extra <= 0) return meter;
  return {
    tokens: meter.tokens + extra,
    startedAt: meter.startedAt > 0 ? meter.startedAt : now,
  };
}

/** Official usage replaced the live estimate for this call. */
export function clearLiveMeter(state: LiveStreamState): LiveStreamState {
  if (state.meter.tokens <= 0 && state.meter.startedAt <= 0) return state;
  return { ...state, meter: EMPTY_LIVE_METER };
}

/**
 * A new model call started (or the run ended). Keep unbilled live tokens so
 * thinking-only max-token retries still show in the footer.
 */
export function settleLiveMeter(state: LiveStreamState): LiveStreamState {
  if (state.meter.tokens <= 0) {
    return state.meter.startedAt <= 0 ? state : { ...state, meter: EMPTY_LIVE_METER };
  }
  return {
    meter: EMPTY_LIVE_METER,
    committed: state.committed + state.meter.tokens,
  };
}

export function liveOutputTokens(state: LiveStreamState): number {
  return state.committed + state.meter.tokens;
}

export function statsLiveTotalTokens(stats: SessionStats, live: LiveStreamState): number {
  return statsTotalTokens(stats) + liveOutputTokens(live);
}

export function statsLiveTokensPerSecond(
  stats: SessionStats,
  live: LiveStreamState,
  now: number,
): number | null {
  const liveMs =
    live.meter.startedAt > 0 ? Math.max(1, now - live.meter.startedAt) : 0;
  const tokens = stats.decodeTokens + liveOutputTokens(live);
  const ms = stats.decodeMs + liveMs;
  if (ms <= 0 || tokens <= 0) return null;
  return tokens / (ms / 1000);
}

/** Average first-token latency across the steps that reported it. */
export function statsFirstTokenMs(stats: SessionStats): number | null {
  if (stats.ttftSteps <= 0) return null;
  return stats.ttftMs / stats.ttftSteps;
}

/** Occupancy percent, rounded and capped; null until both sides are known. */
export function statsOccupancyPercent(stats: SessionStats): number | null {
  const pressure = stats.pressureTokens;
  const window = stats.contextWindow;
  if (typeof pressure !== "number" || typeof window !== "number" || window <= 0) {
    return null;
  }
  return Math.min(100, Math.max(0, Math.round((pressure / window) * 100)));
}

/** True once any composition row has been sampled. */
export function hasContextBreakdown(stats: SessionStats): boolean {
  return (
    stats.systemTokens !== undefined ||
    stats.toolsTokens !== undefined ||
    stats.messageTokens !== undefined ||
    stats.skillsTokens !== undefined ||
    stats.mcpTokens !== undefined ||
    stats.subagentTokens !== undefined
  );
}

/** One non-empty composition row, in the order the panel lists it. */
export type ContextSegmentKey =
  | "system"
  | "tools"
  | "skills"
  | "mcp"
  | "subagent"
  | "messages";
export type ContextBarKey = ContextSegmentKey | "fill";

export interface ContextRow {
  key: ContextSegmentKey;
  tokens: number;
}

/** Ordered non-empty rows shared by the occupancy bar and its legend. */
export function statsContextRows(stats: SessionStats): ContextRow[] {
  const rows: ContextRow[] = [
    { key: "system", tokens: stats.systemTokens ?? 0 },
    { key: "tools", tokens: stats.toolsTokens ?? 0 },
    { key: "skills", tokens: stats.skillsTokens ?? 0 },
    { key: "mcp", tokens: stats.mcpTokens ?? 0 },
    { key: "subagent", tokens: stats.subagentTokens ?? 0 },
    { key: "messages", tokens: stats.messageTokens ?? 0 },
  ];
  return rows.filter((row) => row.tokens > 0);
}

/**
 * Bar segments as a share of occupancy, matching DSH: each part is
 * `percent * tokens / breakdownTotal`. No composition yields one uncolored fill.
 */
export function statsContextSegments(
  stats: SessionStats,
  occupancy: number,
): { key: ContextBarKey; width: number }[] {
  if (occupancy <= 0) return [];
  const rows = statsContextRows(stats);
  const total = rows.reduce((sum, row) => sum + row.tokens, 0);
  if (total <= 0) return [{ key: "fill", width: occupancy }];
  return rows.map((row) => ({
    key: row.key,
    width: (occupancy * row.tokens) / total,
  }));
}

/** Accept whatever an older backend or a replay served, never NaN. */
export function normalizeSessionStats(value: unknown): SessionStats {
  const source =
    value && typeof value === "object" ? (value as Record<string, unknown>) : {};
  const number = (key: string): number => nonNegative(source[key]);
  return {
    turns: number("turns"),
    steps: number("steps"),
    llmMs: number("llmMs"),
    ttftMs: number("ttftMs"),
    ttftSteps: number("ttftSteps"),
    decodeMs: number("decodeMs"),
    decodeTokens: number("decodeTokens"),
    inputTokens: number("inputTokens"),
    cacheReadTokens: number("cacheReadTokens"),
    cacheWriteTokens: number("cacheWriteTokens"),
    outputTokens: number("outputTokens"),
    pressureTokens: optionalNumber(source.pressureTokens),
    contextWindow: optionalNumber(source.contextWindow),
    systemTokens: optionalNumber(source.systemTokens),
    toolsTokens: optionalNumber(source.toolsTokens),
    messageTokens: optionalNumber(source.messageTokens),
    skillsTokens: optionalNumber(source.skillsTokens),
    mcpTokens: optionalNumber(source.mcpTokens),
    subagentTokens: optionalNumber(source.subagentTokens),
    // Turns are numbered from 1 without gaps, so the last replayed turn is the
    // count. This keeps a reconnect mid-turn from counting that turn again.
    lastTurn: optionalNumber(source.lastTurn) ?? number("turns"),
    lastOutputTokens: optionalNumber(source.lastOutputTokens),
  };
}
