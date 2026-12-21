/**
 * Development-only, operation-scoped startup/restore diagnostics.
 *
 * Only fixed stage names, enum-like tokens, booleans, booleans/numbers and HTTP
 * statuses are passed. Credentials, request headers/bodies, raw keychain values,
 * emails and full Server addresses are never sent here.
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
