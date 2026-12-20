/**
 * Tauri desktop preferences for LAN nodes (`lan_nodes`) and per-origin pinned
 * certificates (`lan_trusted`). Web never scans mDNS, but the pure helpers stay
 * usable in tests.
 */
import * as desktop from "./desktopBridge.ts";
import {
  LAN_NODES_PREF_KEY,
  LAN_NODES_PREFIX,
  LAN_TRUSTED_PREF_KEY,
  LAN_TRUSTED_PREFIX,
  forgetLanNode,
  parseLanNodes,
  parseLanTrusted,
  upsertLanNode,
  type SavedLanNode,
} from "./connection.ts";

// Serialize read-modify-write cycles so a scan/util call cannot clobber a
// concurrent 401 forget or successful remember.
let writeQueue: Promise<unknown> = Promise.resolve();

function enqueue<T>(task: () => Promise<T>): Promise<T> {
  const run = writeQueue.then(task, task);
  writeQueue = run.catch(() => {});
  return run;
}

async function readPref(prefKey: string, webKey: string): Promise<string | null> {
  if (desktop.isTauri) {
    return desktop.prefGet(prefKey);
  }
  if (typeof window !== "undefined") {
    try {
      return window.localStorage.getItem(webKey);
    } catch {
      return null;
    }
  }
  return null;
}

async function writePref(prefKey: string, webKey: string, value: string): Promise<void> {
  if (desktop.isTauri) {
    await desktop.prefSet(prefKey, value);
    return;
  }
  if (typeof window !== "undefined") {
    try {
      window.localStorage.setItem(webKey, value);
    } catch {
      // Ignore storage failures; persistence is best-effort.
    }
  }
}

async function loadLanNodesRaw(): Promise<SavedLanNode[]> {
  return parseLanNodes(await readPref(LAN_NODES_PREF_KEY, LAN_NODES_PREFIX));
}

async function loadLanTrustedRaw(): Promise<Record<string, string>> {
  return parseLanTrusted(await readPref(LAN_TRUSTED_PREF_KEY, LAN_TRUSTED_PREFIX));
}

export async function loadLanNodes(): Promise<SavedLanNode[]> {
  await writeQueue.catch(() => {});
  return loadLanNodesRaw();
}

export async function saveLanNodes(nodes: SavedLanNode[]): Promise<void> {
  await writePref(LAN_NODES_PREF_KEY, LAN_NODES_PREFIX, JSON.stringify(nodes));
}

/** Remember/update one LAN node by harness_id; returns the persisted list. */
export function rememberLanNode(entry: SavedLanNode): Promise<SavedLanNode[]> {
  return enqueue(async () => {
    const next = upsertLanNode(await loadLanNodesRaw(), entry);
    await saveLanNodes(next);
    return next;
  });
}

/** Forget one LAN node by harness_id (e.g. after a 401); returns the list. */
export function forgetStoredLanNode(harnessId: string): Promise<SavedLanNode[]> {
  return enqueue(async () => {
    const next = forgetLanNode(await loadLanNodesRaw(), harnessId);
    await saveLanNodes(next);
    return next;
  });
}

export async function loadLanTrusted(): Promise<Record<string, string>> {
  await writeQueue.catch(() => {});
  return loadLanTrustedRaw();
}

export async function saveLanTrusted(trusted: Record<string, string>): Promise<void> {
  await writePref(LAN_TRUSTED_PREF_KEY, LAN_TRUSTED_PREFIX, JSON.stringify(trusted));
}

export function rememberLanTrusted(
  origin: string,
  pem: string,
): Promise<Record<string, string>> {
  return enqueue(async () => {
    const next = {
      ...(await loadLanTrustedRaw()),
      [origin.trim()]: pem.trim(),
    };
    await saveLanTrusted(next);
    return next;
  });
}
