/**
 * Development-only, operation-scoped startup/restore diagnostics.
 *
 * Only fixed stage names, enum-like tokens, booleans, numbers and HTTP
 * statuses are passed. Credentials, request headers/bodies, raw keychain values,
 * emails, response bodies and full Server/node URLs are never sent here.
 */
import * as desktop from "./desktopBridge.ts";

type DiagValue = string | number | boolean | null;

function enabled(): boolean {
  const env = (import.meta as unknown as { env?: { DEV?: boolean; PROD?: boolean } }).env;
  return Boolean(env?.DEV) && !env?.PROD;
}

let sequence = 0;

export function startRestoreOperation(platform: "web" | "tauri"): string {
  if (!enabled()) return `${platform}-0`;
  sequence += 1;
  return `${platform}-${sequence}`;
}

export function diagEvent(
  op: string,
  stage: string,
  fields: Record<string, DiagValue> = {},
): void {
  if (!enabled()) return;
  const event: Record<string, DiagValue> = { op, stage, ...fields };
  try {
    console.info("[session-diag]", event);
  } catch {
    // ignore console failures
  }
  if (desktop.isTauri) {
    void desktop.sessionDiagLog(event).catch(() => {});
  }
}

export type DiagJsonTopType =
  | "object"
  | "array"
  | "string"
  | "number"
  | "boolean"
  | "null"
  | "blank"
  | "invalid";

export type DiagReadResult = "ok" | "error" | "skipped";

export interface RequestDiagFields {
  /** Fixed API category; never a full URL or path with identifiers. */
  api: string;
  status: number | null;
  durationMs: number;
  readResult: DiagReadResult;
  /** UTF-8 byte length of the decoded response text, never its content. */
  bytes: number | null;
  jsonTop: DiagJsonTopType | null;
  /** Fixed reason token such as ok/http_error/network_error/invalid_json. */
  endReason: string;
}

const firstFailures = new Map<string, Set<string>>();

/** UTF-8 byte count without retaining or logging the response text. */
export function utf8ByteLength(text: string): number {
  try {
    return new TextEncoder().encode(text).length;
  } catch {
    return text.length;
  }
}

/** Classify JSON text by top-level type without exposing any content. */
export function jsonTopType(text: string): DiagJsonTopType {
  if (!text.trim()) return "blank";
  try {
    const value: unknown = JSON.parse(text);
    if (value === null) return "null";
    if (Array.isArray(value)) return "array";
    const kind = typeof value;
    if (kind === "object" || kind === "string" || kind === "number" || kind === "boolean") {
      return kind;
    }
    return "invalid";
  } catch {
    return "invalid";
  }
}

/**
 * Remember the first failure for each operation/API category so later errors
 * cannot hide the initial failure. Returns true only the first time `api`
 * fails within `op`.
 */
export function markFirstFailure(op: string, api: string): boolean {
  let seen = firstFailures.get(op);
  if (!seen) {
    seen = new Set<string>();
    firstFailures.set(op, seen);
  }
  if (seen.has(api)) return false;
  seen.add(api);
  return true;
}

/**
 * Record one request outcome with only non-sensitive metadata. The first
 * failure for each operation/API category is marked so later errors cannot
 * hide the initial failure.
 */
export function diagRequest(op: string, fields: RequestDiagFields): void {
  if (!enabled()) return;
  const firstFailure =
    fields.endReason !== "ok" ? markFirstFailure(op, fields.api) : false;
  diagEvent(op, "request", {
    api: fields.api,
    status: fields.status,
    duration_ms: fields.durationMs,
    read_result: fields.readResult,
    bytes: fields.bytes,
    json_top: fields.jsonTop,
    end_reason: fields.endReason,
    first_failure: firstFailure,
  });
}

export function resetRequestDiagnosticsForTests(): void {
  firstFailures.clear();
}
