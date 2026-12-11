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
