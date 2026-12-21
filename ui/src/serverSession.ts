/**
 * Desktop Server session binding and per-account last-device preferences.
 *
 * A desktop Bearer session is only ever sent to the normalized Server origin
 * it was issued for. The legacy raw `server_session` value is migrated only
 * when the stored `server_url` preference confirms the same origin.
 */
import * as desktop from "./desktopBridge.ts";
import {
  DEV_DEFAULT_SERVER_URL,
  normalizeServerUrl,
  RELEASE_SERVER_URL,
} from "./serverClient.ts";

export const SERVER_SESSION_KEY = "server_session_v2";
export const LEGACY_SERVER_SESSION_KEY = "server_session";
export const SERVER_URL_PREF_KEY = "server_url";
export const LAST_DEVICES_PREF_KEY = "server_last_devices";
export const MANUAL_NODES_KEY = "xgrass.manual_nodes";
export const MANUAL_PREF_KEY = "manual_nodes";

export interface BoundServerSession {
  serverUrl: string;
  token: string;
  userId?: string;
}

export function parseBoundServerSession(
  raw: string | null | undefined,
  expectedUrl: string,
): BoundServerSession | null {
  if (!raw) return null;
  let parsed: unknown;
  try {
    parsed = JSON.parse(raw);
  } catch {
    return null;
  }
  if (!parsed || typeof parsed !== "object" || Array.isArray(parsed)) return null;
  const record = parsed as Record<string, unknown>;
  if (typeof record.serverUrl !== "string" || typeof record.token !== "string") {
    return null;
  }
  const token = record.token.trim();
  if (!token) return null;
  let storedOrigin: string;
  let expectedOrigin: string;
  try {
    storedOrigin = normalizeServerUrl(record.serverUrl);
    expectedOrigin = normalizeServerUrl(expectedUrl);
  } catch {
    return null;
  }
  if (storedOrigin !== expectedOrigin) return null;
  return {
    serverUrl: expectedOrigin,
    token,
    userId: typeof record.userId === "string" && record.userId ? record.userId : undefined,
  };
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

/**
 * Confirm which Server a legacy raw token belonged to before using it.
 * Release builds always targeted RELEASE_SERVER_URL (stored debug prefs were
 * ignored); dev builds used the stored origin, or the dev default when unset.
 * An unparsable stored origin cannot be confirmed and requires a new login.
 */
export function migrateLegacyServerSession(
  input: LegacyMigrationInput,
): LegacyMigrationResult {
  if (!input.isDesktop) return { session: null, confirmed: false };
  const token = (input.legacyToken ?? "").trim();
  if (!token) return { session: null, confirmed: false };
  let expectedOrigin: string;
  try {
    expectedOrigin = normalizeServerUrl(input.expectedUrl);
  } catch {
    return { session: null, confirmed: false };
  }
  const pref = (input.storedPref ?? "").trim();
  let legacyOrigin: string;
  if (input.isRelease) {
    legacyOrigin = RELEASE_SERVER_URL;
  } else if (pref) {
    try {
      legacyOrigin = normalizeServerUrl(pref);
    } catch {
      return { session: null, confirmed: false };
    }
  } else {
    legacyOrigin = DEV_DEFAULT_SERVER_URL;
  }
  if (legacyOrigin !== expectedOrigin) return { session: null, confirmed: false };
  return {
    session: { serverUrl: expectedOrigin, token },
    confirmed: true,
  };
}

export async function saveBoundServerSession(
  serverUrl: string,
  token: string,
  userId?: string,
): Promise<void> {
  if (!desktop.isTauri) return;
  const origin = normalizeServerUrl(serverUrl);
  const envelope: BoundServerSession = {
    serverUrl: origin,
    token: token.trim(),
    ...(userId ? { userId } : {}),
  };
  await desktop.secureStoreSet(SERVER_SESSION_KEY, JSON.stringify(envelope));
}

export async function clearBoundServerSession(): Promise<void> {
  if (!desktop.isTauri) return;
  await desktop.secureStoreDelete(SERVER_SESSION_KEY).catch(() => {});
  await desktop.secureStoreDelete(LEGACY_SERVER_SESSION_KEY).catch(() => {});
}

export async function loadBoundServerSession(
  expectedUrl: string,
): Promise<BoundServerSession | null> {
  if (!desktop.isTauri) return null;
  const stored = await desktop.secureStoreGet(SERVER_SESSION_KEY).catch(() => null);
  const parsed = parseBoundServerSession(stored, expectedUrl);
  if (parsed) return parsed;
  if (stored) {
    // A v2 record exists but belongs to another origin: never fall back to
    // legacy data or send it here.
    return null;
  }
  const legacyToken = await desktop
    .secureStoreGet(LEGACY_SERVER_SESSION_KEY)
    .catch(() => null);
  if (!legacyToken) return null;
  const storedPref = await desktop.prefGet(SERVER_URL_PREF_KEY).catch(() => null);
  const env = (import.meta as unknown as { env?: { PROD?: boolean } }).env;
  const result = migrateLegacyServerSession({
    legacyToken,
    storedPref,
    expectedUrl,
    isDesktop: true,
    isRelease: Boolean(env?.PROD),
  });
  if (!result.session) return null;
  await desktop
    .secureStoreSet(SERVER_SESSION_KEY, JSON.stringify(result.session))
    .catch(() => {});
  await desktop
    .secureStoreDelete(LEGACY_SERVER_SESSION_KEY)
    .catch(() => {});
  return result.session;
}

/** Read-only token lookup for helpers outside the React state controller. */
export async function readBoundSessionToken(
  expectedUrl: string,
): Promise<string | null> {
  return (await loadBoundServerSession(expectedUrl))?.token ?? null;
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
