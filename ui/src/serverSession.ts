/**
 * Desktop Server session binding and per-account last-device preferences.
 *
 * A desktop Bearer session is only ever sent to the normalized Server origin
 * it was issued for. Rust migrates the same key name between keychain
 * backends; this module owns the `server_session` -> `server_session_v2`
 * format/source binding migration and never falls back from a corrupt or
 * cross-origin v2 record to the legacy entry.
 */
import * as desktop from "./desktopBridge.ts";
import type { ServerUrlPrefRead } from "./desktopBridge.ts";
import {
  DEV_DEFAULT_SERVER_URL,
  normalizeServerUrl,
  RELEASE_SERVER_URL,
} from "./serverClient.ts";

export const SERVER_SESSION_KEY = "server_session_v2";
export const LEGACY_SERVER_SESSION_KEY = "server_session";
export const CLIENT_INSTALL_KEY = "server_client_install_v1";
export const SERVER_URL_PREF_KEY = "server_url";
export const LAST_DEVICES_PREF_KEY = "server_last_devices";
export const MANUAL_NODES_KEY = "xgrass.manual_nodes";
export const MANUAL_PREF_KEY = "manual_nodes";

export interface BoundServerSession {
  serverUrl: string;
  token: string;
  userId?: string;
}

export type BoundSessionClassification =
  | { status: "ok"; session: BoundServerSession }
  | { status: "invalid" }
  | { status: "mismatch"; storedOrigin: string };

/** Parse and classify a stored v2 envelope for the expected normalized origin. */
export function classifyBoundServerSession(
  raw: string | null | undefined,
  expectedUrl: string,
): BoundSessionClassification {
  if (raw === null || raw === undefined) return { status: "invalid" };
  let parsed: unknown;
  try {
    parsed = JSON.parse(raw);
  } catch {
    return { status: "invalid" };
  }
  if (!parsed || typeof parsed !== "object" || Array.isArray(parsed)) {
    return { status: "invalid" };
  }
  const record = parsed as Record<string, unknown>;
  if (typeof record.serverUrl !== "string" || typeof record.token !== "string") {
    return { status: "invalid" };
  }
  const token = record.token.trim();
  if (!token) return { status: "invalid" };
  let storedOrigin: string;
  let expectedOrigin: string;
  try {
    storedOrigin = normalizeServerUrl(record.serverUrl);
    expectedOrigin = normalizeServerUrl(expectedUrl);
  } catch {
    return { status: "invalid" };
  }
  if (storedOrigin !== expectedOrigin) {
    return { status: "mismatch", storedOrigin };
  }
  return {
    status: "ok",
    session: {
      serverUrl: expectedOrigin,
      token,
      userId: typeof record.userId === "string" && record.userId ? record.userId : undefined,
    },
  };
}

export function parseBoundServerSession(
  raw: string | null | undefined,
  expectedUrl: string,
): BoundServerSession | null {
  const result = classifyBoundServerSession(raw, expectedUrl);
  return result.status === "ok" ? result.session : null;
}

export interface LegacyMigrationInput {
  legacyToken: string | null | undefined;
  storedPref: string | null | undefined;
  expectedUrl: string;
  isDesktop: boolean;
  isRelease: boolean;
}

export interface LegacyMigrationResult {
  session: BoundServerSession | null;
  /** True when the legacy token was confirmed for `expectedUrl`. */
  confirmed: boolean;
}

export interface StrictLegacyMigrationInput {
  legacyToken: string | null | undefined;
  pref: ServerUrlPrefRead;
  expectedUrl: string;
  isDesktop: boolean;
  isRelease: boolean;
}

export type LegacyConfirmation =
  | { status: "ok"; session: BoundServerSession }
  | { status: "absent" }
  | { status: "invalid" }
  | { status: "mismatch"; reason: "origin_mismatch" | "invalid_pref" }
  | { status: "pref_error"; reason: "read_error" | "corrupt" };

/**
 * Confirm which Server a legacy raw token belonged to before using it.
 * Release builds always targeted RELEASE_SERVER_URL (stored debug prefs are
 * ignored). Dev builds use the stored origin; only truly missing/unset prefs
 * fall back to the dev default. Read errors/corrupt JSON cannot be confirmed.
 */
export function confirmLegacyServerSession(
  input: StrictLegacyMigrationInput,
): LegacyConfirmation {
  if (!input.isDesktop) return { status: "absent" };
  if (input.legacyToken === null || input.legacyToken === undefined) {
    return { status: "absent" };
  }
  const token = input.legacyToken.trim();
  if (!token) return { status: "invalid" };
  let expectedOrigin: string;
  try {
    expectedOrigin = normalizeServerUrl(input.expectedUrl);
  } catch {
    return { status: "invalid" };
  }

  let legacyOrigin: string;
  if (input.isRelease) {
    legacyOrigin = RELEASE_SERVER_URL;
  } else {
    const pref = input.pref;
    if (pref.status === "read_error" || pref.status === "corrupt") {
      return { status: "pref_error", reason: pref.status };
    }
    if (pref.status === "found") {
      const rawPref = (pref.value ?? "").trim();
      if (!rawPref) {
        legacyOrigin = DEV_DEFAULT_SERVER_URL;
      } else {
        try {
          legacyOrigin = normalizeServerUrl(rawPref);
        } catch {
          return { status: "mismatch", reason: "invalid_pref" };
        }
      }
    } else if (pref.status === "missing" || pref.status === "unset") {
      legacyOrigin = DEV_DEFAULT_SERVER_URL;
    } else {
      return { status: "pref_error", reason: "read_error" };
    }
  }
  if (legacyOrigin !== expectedOrigin) {
    return { status: "mismatch", reason: "origin_mismatch" };
  }
  return {
    status: "ok",
    session: { serverUrl: expectedOrigin, token },
  };
}

/** Backwards-compatible pure helper used by existing tests. */
export function migrateLegacyServerSession(
  input: LegacyMigrationInput,
): LegacyMigrationResult {
  const rawPref = (input.storedPref ?? "").trim();
  const pref: ServerUrlPrefRead = rawPref
    ? { status: "found", value: input.storedPref ?? "" }
    : { status: "unset", value: null };
  const result = confirmLegacyServerSession({
    legacyToken: input.legacyToken,
    pref,
    expectedUrl: input.expectedUrl,
    isDesktop: input.isDesktop,
    isRelease: input.isRelease,
  });
  if (result.status !== "ok") return { session: null, confirmed: false };
  return { session: result.session, confirmed: true };
}

export type DesktopServerUrlResolution =
  | {
      status: "ok";
      serverUrl: string;
      source: "release" | "pref" | "pref_unset" | "pref_missing" | "dev_default";
      prefStatus: string;
      errorCode: string | null;
    }
  | {
      status: "error";
      reason: "read_error" | "corrupt" | "invalid";
      prefStatus: string;
      errorCode: string | null;
    };

/**
 * Strict desktop Server origin resolution: release builds stay fixed; dev only
 * uses the dev default when the preference is truly missing/unset. A corrupt
 * file, read failure or invalid stored URL are surfaced instead of silently
 * switching origins.
 */
export function resolveDesktopServerUrl(input: {
  isRelease: boolean;
  pref: ServerUrlPrefRead;
}): DesktopServerUrlResolution {
  if (input.isRelease) {
    return {
      status: "ok",
      serverUrl: RELEASE_SERVER_URL,
      source: "release",
      prefStatus: input.pref.status,
      errorCode: null,
    };
  }
  const pref = input.pref;
  const errorCode = pref.errorCode ?? null;
  if (pref.status === "read_error") {
    return { status: "error", reason: "read_error", prefStatus: pref.status, errorCode };
  }
  if (pref.status === "corrupt") {
    return { status: "error", reason: "corrupt", prefStatus: pref.status, errorCode };
  }
  if (pref.status === "found") {
    const raw = (pref.value ?? "").trim();
    if (!raw) {
      return {
        status: "ok",
        serverUrl: DEV_DEFAULT_SERVER_URL,
        source: "pref_unset",
        prefStatus: pref.status,
        errorCode,
      };
    }
    try {
      return {
        status: "ok",
        serverUrl: normalizeServerUrl(raw),
        source: "pref",
        prefStatus: pref.status,
        errorCode,
      };
    } catch {
      return { status: "error", reason: "invalid", prefStatus: pref.status, errorCode };
    }
  }
  if (pref.status === "missing") {
    return {
      status: "ok",
      serverUrl: DEV_DEFAULT_SERVER_URL,
      source: "pref_missing",
      prefStatus: pref.status,
      errorCode,
    };
  }
  if (pref.status === "unset") {
    return {
      status: "ok",
      serverUrl: DEV_DEFAULT_SERVER_URL,
      source: "pref_unset",
      prefStatus: pref.status,
      errorCode,
    };
  }
  return { status: "error", reason: "read_error", prefStatus: String(pref.status), errorCode };
}

export type BoundSessionLoadResult =
  | {
      status: "ok";
      session: BoundServerSession;
      version: "v2" | "legacy";
      migrated: boolean;
      legacyCleanupFailed: boolean;
    }
  | { status: "absent" }
  | { status: "invalid"; version: "v2" | "legacy" }
  | {
      status: "mismatch";
      version: "v2" | "legacy";
      reason: "origin_mismatch" | "invalid_pref";
    }
  | { status: "pref_error"; reason: "read_error" | "corrupt" }
  | {
      status: "error";
      stage: "resolve" | "read_v2" | "read_legacy" | "write_v2" | "verify_v2";
      kind: StoreErrorKind;
      message: string;
    };

export type StoreErrorKind =
  | "cancelled"
  | "denied"
  | "locked"
  | "unavailable"
  | "missing_entitlement"
  | "readback_mismatch"
  | "other";

const STORE_ERROR_RE = /^store_error:([a-z_]+):(.*)$/s;
const STORE_ERROR_KINDS: ReadonlySet<string> = new Set([
  "cancelled",
  "denied",
  "locked",
  "unavailable",
  "missing_entitlement",
  "readback_mismatch",
  "other",
]);

export function parseStoreError(error: unknown): { kind: StoreErrorKind; message: string } {
  const raw = failureMessage(error);
  const match = STORE_ERROR_RE.exec(raw);
  if (!match) return { kind: "other", message: raw };
  const kind = STORE_ERROR_KINDS.has(match[1]) ? (match[1] as StoreErrorKind) : "other";
  return { kind, message: match[2] };
}

function failureMessage(error: unknown): string {
  if (error instanceof Error && error.message) return error.message;
  return String(error ?? "unknown error");
}

function storeFailure(
  stage: "resolve" | "read_v2" | "read_legacy" | "write_v2" | "verify_v2",
  error: unknown,
): Extract<BoundSessionLoadResult, { status: "error" }> {
  if (stage === "resolve") {
    return { status: "error", stage, kind: "other", message: failureMessage(error) };
  }
  const parsed = parseStoreError(error);
  return { status: "error", stage, kind: parsed.kind, message: parsed.message };
}

// Serialize save/migrate/clear so an older cleanup cannot race a newer write.
let sessionMutationQueue: Promise<unknown> = Promise.resolve();
let sessionStateVersion = 0;

function enqueueSessionMutation<T>(task: () => Promise<T>): Promise<T> {
  const run = sessionMutationQueue.then(task, task);
  sessionMutationQueue = run.then(
    () => undefined,
    () => undefined,
  );
  return run;
}

/** Version for helper caches (relay auth): changes on save/clear/migrate/retry. */
export function getSessionStateVersion(): number {
  return sessionStateVersion;
}

/** Manual restore retry should allow background helpers to read again. */
export function noteSessionReadRetry(): void {
  sessionStateVersion += 1;
}

const inFlightReads = new Map<string, Promise<BoundSessionLoadResult>>();

async function migrateLegacyRecord(
  expectedOrigin: string,
  session: BoundServerSession,
  capturedVersion: number,
): Promise<BoundSessionLoadResult> {
  return enqueueSessionMutation(async (): Promise<BoundSessionLoadResult> => {
    if (capturedVersion !== sessionStateVersion) {
      return {
        status: "error",
        stage: "write_v2",
        kind: "other",
        message: "会话状态已变更，已取消旧登录信息迁移",
      };
    }
    try {
      await desktop.secureStoreSet(SERVER_SESSION_KEY, JSON.stringify(session));
    } catch (error) {
      return storeFailure("write_v2", error);
    }
    let readback: string | null;
    try {
      readback = await desktop.secureStoreGet(SERVER_SESSION_KEY);
    } catch (error) {
      return storeFailure("verify_v2", error);
    }
    const verified = classifyBoundServerSession(readback, expectedOrigin);
    if (
      verified.status !== "ok" ||
      verified.session.token !== session.token ||
      verified.session.serverUrl !== session.serverUrl
    ) {
      return {
        status: "error",
        stage: "verify_v2",
        kind: "readback_mismatch",
        message: "写入安全存储后校验失败",
      };
    }
    sessionStateVersion += 1;
    let legacyCleanupFailed = false;
    try {
      await desktop.secureStoreDelete(LEGACY_SERVER_SESSION_KEY);
    } catch {
      legacyCleanupFailed = true;
    }
    return {
      status: "ok",
      session: verified.session,
      version: "legacy",
      migrated: true,
      legacyCleanupFailed,
    };
  });
}

async function runSessionLoad(
  expectedOrigin: string,
  isRelease: boolean,
): Promise<BoundSessionLoadResult> {
  let rawV2: string | null;
  try {
    rawV2 = await desktop.secureStoreGet(SERVER_SESSION_KEY);
  } catch (error) {
    return storeFailure("read_v2", error);
  }

  if (rawV2 !== null) {
    const classified = classifyBoundServerSession(rawV2, expectedOrigin);
    if (classified.status === "ok") {
      return {
        status: "ok",
        session: classified.session,
        version: "v2",
        migrated: false,
        legacyCleanupFailed: false,
      };
    }
    if (classified.status === "mismatch") {
      return { status: "mismatch", version: "v2", reason: "origin_mismatch" };
    }
    // Corrupt v2: never fall back to legacy or auto-delete it.
    return { status: "invalid", version: "v2" };
  }

  // v2 was truly not found: only now consult the legacy raw token entry.
  let rawLegacy: string | null;
  try {
    rawLegacy = await desktop.secureStoreGet(LEGACY_SERVER_SESSION_KEY);
  } catch (error) {
    return storeFailure("read_legacy", error);
  }
  if (rawLegacy === null) return { status: "absent" };

  let pref: ServerUrlPrefRead;
  if (isRelease) {
    pref = { status: "unset", value: null, errorCode: null };
  } else {
    try {
      pref = await desktop.serverUrlPrefGet();
    } catch {
      return {
        status: "pref_error",
        reason: "read_error",
      };
    }
  }

  const confirmed = confirmLegacyServerSession({
    legacyToken: rawLegacy,
    pref,
    expectedUrl: expectedOrigin,
    isDesktop: true,
    isRelease,
  });
  if (confirmed.status === "absent") return { status: "absent" };
  if (confirmed.status === "invalid") return { status: "invalid", version: "legacy" };
  if (confirmed.status === "mismatch") {
    return { status: "mismatch", version: "legacy", reason: confirmed.reason };
  }
  if (confirmed.status === "pref_error") {
    return { status: "pref_error", reason: confirmed.reason };
  }
  return migrateLegacyRecord(expectedOrigin, confirmed.session, sessionStateVersion);
}

/**
 * Read the bound desktop session. Concurrent reads for the same origin/release
 * mode share one operation; after it settles (including failures) a manual
 * retry performs a fresh read. Errors are categorized, never collapsed to null.
 */
export function loadBoundServerSession(
  expectedUrl: string,
  options: { isRelease?: boolean } = {},
): Promise<BoundSessionLoadResult> {
  if (!desktop.isTauri) return Promise.resolve({ status: "absent" });
  let expectedOrigin: string;
  try {
    expectedOrigin = normalizeServerUrl(expectedUrl);
  } catch {
    return Promise.resolve({
      status: "error",
      stage: "resolve",
      kind: "other",
      message: "Server 地址无效",
    });
  }
  const isRelease = Boolean(options.isRelease);
  const key = `${isRelease ? "release" : "dev"}|${expectedOrigin}`;
  const existing = inFlightReads.get(key);
  if (existing) return existing;
  const task = runSessionLoad(expectedOrigin, isRelease).finally(() => {
    if (inFlightReads.get(key) === task) inFlightReads.delete(key);
  });
  inFlightReads.set(key, task);
  return task;
}

export async function saveBoundServerSession(
  serverUrl: string,
  token: string,
  userId?: string,
): Promise<void> {
  if (!desktop.isTauri) return;
  const origin = normalizeServerUrl(serverUrl);
  const trimmed = token.trim();
  if (!trimmed) throw new Error("缺少会话凭据");
  const envelope: BoundServerSession = {
    serverUrl: origin,
    token: trimmed,
    ...(userId ? { userId } : {}),
  };
  sessionStateVersion += 1;
  await enqueueSessionMutation(async () => {
    await desktop.secureStoreSet(SERVER_SESSION_KEY, JSON.stringify(envelope));
  });
}

function parseClientInstallRecord(
  raw: string | null | undefined,
  expectedUrl: string,
): string | null {
  if (!raw) return null;
  let parsed: unknown;
  try {
    parsed = JSON.parse(raw);
  } catch {
    return null;
  }
  if (!parsed || typeof parsed !== "object" || Array.isArray(parsed)) return null;
  const record = parsed as Record<string, unknown>;
  if (typeof record.serverUrl !== "string" || typeof record.credential !== "string") {
    return null;
  }
  const credential = record.credential.trim();
  if (!credential) return null;
  try {
    if (normalizeServerUrl(record.serverUrl) !== normalizeServerUrl(expectedUrl)) {
      return null;
    }
  } catch {
    return null;
  }
  return credential;
}

/** Desktop-only install credential; survives logout so the next login reuses it. */
export async function loadClientInstall(serverUrl: string): Promise<string | null> {
  if (!desktop.isTauri) return null;
  let expectedOrigin: string;
  try {
    expectedOrigin = normalizeServerUrl(serverUrl);
  } catch {
    return null;
  }
  try {
    const raw = await desktop.secureStoreGet(CLIENT_INSTALL_KEY);
    return parseClientInstallRecord(raw, expectedOrigin);
  } catch {
    return null;
  }
}

export async function saveClientInstall(serverUrl: string, credential: string): Promise<void> {
  if (!desktop.isTauri) return;
  const origin = normalizeServerUrl(serverUrl);
  const trimmed = credential.trim();
  if (!trimmed) return;
  await desktop.secureStoreSet(
    CLIENT_INSTALL_KEY,
    JSON.stringify({ serverUrl: origin, credential: trimmed }),
  );
}

export async function clearClientInstall(): Promise<void> {
  if (!desktop.isTauri) return;
  try {
    await desktop.secureStoreDelete(CLIENT_INSTALL_KEY);
  } catch {
    // Best-effort; a stale credential is retried without it on the next login.
  }
}

export async function clearBoundServerSession(): Promise<void> {
  if (!desktop.isTauri) return;
  sessionStateVersion += 1;
  await enqueueSessionMutation(async () => {
    const failures: string[] = [];
    try {
      await desktop.secureStoreDelete(SERVER_SESSION_KEY);
    } catch (error) {
      failures.push(`v2: ${failureMessage(error)}`);
    }
    try {
      await desktop.secureStoreDelete(LEGACY_SERVER_SESSION_KEY);
    } catch (error) {
      failures.push(`legacy: ${failureMessage(error)}`);
    }
    if (failures.length > 0) {
      throw new Error(`清理登录信息失败：${failures.join("；")}`);
    }
  });
}

/** Read-only token lookup for helpers outside the React state controller. */
export async function readBoundSessionToken(
  expectedUrl: string,
  options: { isRelease?: boolean } = {},
): Promise<string | null> {
  const result = await loadBoundServerSession(expectedUrl, options);
  return result.status === "ok" ? result.session.token : null;
}

export type LastDeviceMap = Record<string, string>;

export function lastDeviceKey(serverUrl: string, userId: string): string {
  return `${encodeURIComponent(serverUrl)}|${encodeURIComponent(userId)}`;
}

export function parseLastDeviceMap(raw: string | null | undefined): LastDeviceMap {
  if (!raw) return {};
  try {
    const parsed: unknown = JSON.parse(raw);
    if (!parsed || typeof parsed !== "object" || Array.isArray(parsed)) return {};
    const map: LastDeviceMap = {};
    for (const [key, value] of Object.entries(parsed as Record<string, unknown>)) {
      // Only a harness_id string is ever stored; ignore legacy object entries.
      if (typeof value === "string" && value.trim()) map[key] = value.trim();
    }
    return map;
  } catch {
    return {};
  }
}

export function withLastDevice(
  map: LastDeviceMap,
  serverUrl: string,
  userId: string,
  harnessId: string,
): LastDeviceMap {
  const id = harnessId.trim();
  if (!id) return map;
  return { ...map, [lastDeviceKey(serverUrl, userId)]: id };
}

async function readLastDeviceRaw(): Promise<string | null> {
  if (desktop.isTauri) {
    return desktop.prefGet(LAST_DEVICES_PREF_KEY).catch(() => null);
  }
  if (typeof window !== "undefined" && window.localStorage) {
    return window.localStorage.getItem(`xgrass.${LAST_DEVICES_PREF_KEY}`);
  }
  return null;
}

async function writeLastDeviceRaw(raw: string): Promise<void> {
  if (desktop.isTauri) {
    await desktop.prefSet(LAST_DEVICES_PREF_KEY, raw);
    return;
  }
  if (typeof window !== "undefined" && window.localStorage) {
    window.localStorage.setItem(`xgrass.${LAST_DEVICES_PREF_KEY}`, raw);
  }
}

export async function loadLastDevice(
  serverUrl: string,
  userId: string,
): Promise<string | null> {
  if (!userId || !serverUrl) {
    if (!userId) return null;
  }
  const map = parseLastDeviceMap(await readLastDeviceRaw());
  const value = map[lastDeviceKey(serverUrl, userId)];
  return value && value.trim() ? value.trim() : null;
}

export async function rememberLastDevice(
  serverUrl: string,
  userId: string,
  harnessId: string,
): Promise<void> {
  if (!userId || !harnessId.trim()) return;
  const map = parseLastDeviceMap(await readLastDeviceRaw());
  const next = withLastDevice(map, serverUrl, userId, harnessId);
  await writeLastDeviceRaw(JSON.stringify(next));
}
