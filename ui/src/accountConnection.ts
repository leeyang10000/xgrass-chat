/**
 * Shared account-device connection logic used by login, startup restore,
 * manual device switching and Android-aligned flows.
 */
import * as desktop from "./desktopBridge.ts";
import type {
  LanCandidate,
  LanVerifyResult,
  SidecarInfo,
} from "./desktopBridge.ts";
import { transport, type ConfigureNodeInput } from "./transport.ts";
import { HarnessError } from "./harnessClient.ts";
import type { ClaimedKey } from "./serverClient.ts";
import {
  deviceDisplayName,
  planCandidates,
  type ConnectionCandidate,
  type NodeConnection,
  type SavedLanNode,
} from "./connection.ts";
import {
  loadLanNodes,
  loadLanTrusted,
  forgetStoredLanNode,
  rememberLanNode,
  rememberLanTrusted,
} from "./lanNodes.ts";
import { isLanRelayFallbackError } from "./connectionErrors.ts";

export interface AccountConnectionDeps {
  discoverLan?: () => Promise<LanCandidate[]>;
  verifyLan?: (
    origin: string,
    caPem: string | null,
  ) => Promise<LanVerifyResult>;
  loadLanNodes?: () => Promise<SavedLanNode[]>;
  loadLanTrusted?: () => Promise<Record<string, string>>;
  configureNode?: (input: ConfigureNodeInput) => Promise<NodeConnection>;
}

export interface ConnectAccountDeviceOptions {
  key: ClaimedKey;
  displayName?: string;
  isTauri: boolean;
  /** Normalized Server API base used for relay access tickets. */
  serverUrl: string;
  sidecar?: SidecarInfo | null;
  /** Optional cancellation probe checked between async steps. */
  isCurrent?: () => boolean;
  /** Maximum LAN discovery wait for remote targets. */
  lanWaitMs?: number;
  /** Skip LAN candidates and go straight to the trusted relay. */
  skipLan?: boolean;
  /** Skip the relay candidate; used to upgrade an existing relay session to LAN. */
  skipRelay?: boolean;
  /** Test/embedding seam; production uses the Tauri bridge and transport. */
  deps?: AccountConnectionDeps;
}

function resolveDeps(options: ConnectAccountDeviceOptions): Required<AccountConnectionDeps> {
  const custom = options.deps;
  return {
    discoverLan: custom?.discoverLan ?? (() => desktop.lanDiscover()),
    verifyLan:
      custom?.verifyLan ??
      ((origin, caPem) => desktop.lanVerify(origin, caPem)),
    loadLanNodes: custom?.loadLanNodes ?? loadLanNodes,
    loadLanTrusted: custom?.loadLanTrusted ?? loadLanTrusted,
    configureNode:
      custom?.configureNode ??
      ((input) => transport.configureNode(input)),
  };
}

function staleError(): HarnessError {
  return new HarnessError("连接选择已变更，旧尝试已取消", {
    code: "stale_connection",
    stale: true,
    aborted: true,
  });
}

function assertCurrent(isCurrent?: () => boolean): void {
  if (isCurrent && !isCurrent()) throw staleError();
}

function normalizeOriginOrError(origin: string): string {
  try {
    return new URL(origin).origin;
  } catch {
    return origin;
  }
}

async function verifyLanOrigin(
  origin: string,
  trusted: Record<string, string>,
  verifyCache: Map<string, LanVerifyResult>,
  verifyLan: (
    origin: string,
    caPem: string | null,
  ) => Promise<LanVerifyResult>,
): Promise<LanVerifyResult> {
  let normalized = origin;
  try {
    const parsed = new URL(origin);
    normalized = parsed.origin;
  } catch (error) {
    return { ok: false, kind: "invalid", message: String((error as Error).message ?? error) };
  }
  const caPem = trusted[normalized] ?? null;
  const cacheKey = `${normalized}|${caPem ?? ""}`;
  const cached = verifyCache.get(cacheKey);
  if (cached?.ok) return cached;
  try {
    const verdict = await verifyLan(normalized, caPem);
    if (verdict.ok) verifyCache.set(cacheKey, verdict);
    return verdict;
  } catch (error) {
    return {
      ok: false,
      kind: "unreachable",
      message: error instanceof Error ? error.message : String(error),
    };
  }
}

/**
 * Prefer explicit IPv4 saved/discovered origins over `.local` hostnames so a
 * desktop does not resolve `.local` to link-local IPv6 first.
 */
function lanOriginRank(origin: string): number {
  try {
    const host = new URL(origin).hostname.toLowerCase();
    if (/^\d{1,3}(?:\.\d{1,3}){3}$/.test(host)) return 0;
    if (host.endsWith(".local")) return 3;
    return 1;
  } catch {
    return 4;
  }
}

async function withTimeout<T>(promise: Promise<T>, ms: number, fallback: T): Promise<T> {
  let timer: ReturnType<typeof setTimeout> | null = null;
  try {
    return await Promise.race([
      promise,
      new Promise<T>((resolve) => {
        timer = setTimeout(() => resolve(fallback), ms);
        (timer as unknown as { unref?: () => void }).unref?.();
      }),
    ]);
  } finally {
    if (timer !== null) clearTimeout(timer);
  }
}

function isNetworkFailure(error: unknown): boolean {
  return error instanceof HarnessError && error.network;
}

/**
 * Try only legal candidates for one claimed account device: matching local
 * sidecar first (without waiting for LAN discovery), then verified LAN
 * candidates for the same harness id, then the trusted native relay.
 */
export async function connectAccountDevice(
  options: ConnectAccountDeviceOptions,
): Promise<NodeConnection> {
  const { key, isTauri, serverUrl } = options;
  const deps = resolveDeps(options);
  const label = options.displayName || deviceDisplayName(key, [key]);
  const check = () => assertCurrent(options.isCurrent);
  check();

  // 1. Matching local sidecar on loopback first (no LAN wait).
  const sidecar = options.sidecar;
  const matchingSidecar =
    isTauri && sidecar?.status === "ready" && sidecar.origin && sidecar.harness_id === key.harness_id
      ? sidecar
      : null;
  let lastError: unknown = null;
  if (matchingSidecar) {
    try {
      check();
      const connection = await deps.configureNode({
        origin: matchingSidecar.origin,
        token: key.token,
        tokenKind: "api",
        harnessId: key.harness_id,
        protocolVersion: 1,
        label,
        local: true,
        source: "sidecar",
        keyId: key.id,
        relayApiBase: serverUrl,
        manageToken: matchingSidecar.manage_token ?? null,
        accountBound: true,
      });
      check();
      return connection;
    } catch (error) {
      if (error instanceof HarnessError && error.code === "stale_connection") throw error;
      if (!isNetworkFailure(error)) throw error;
      lastError = error;
    }
  }
  check();

  const lanCandidates: ConnectionCandidate[] = [];
  let lanVerificationError: unknown = null;
  let trusted: Record<string, string> = {};
  if (isTauri && !options.skipLan) {
    const [loadedTrusted, savedNodes, discovered] = await Promise.all([
      deps.loadLanTrusted().catch((): Record<string, string> => ({})),
      deps.loadLanNodes().catch((): SavedLanNode[] => []),
      withTimeout(
        deps.discoverLan().catch((): LanCandidate[] => []),
        options.lanWaitMs ?? 3000,
        [],
      ),
    ]);
    check();
    trusted = loadedTrusted;
    const verifyCache = new Map<string, LanVerifyResult>();
    // Saved LAN endpoints are local transport memories: keep the Server
    // claimed Bearer, but reuse the remembered origin and pinned CA.
    const savedOrigin = savedNodes.find(
      (node) => node.harnessId === key.harness_id && node.origin.trim(),
    )?.origin;
    const discoveredOrigins = discovered
      .filter((candidate) => candidate.id === key.harness_id && candidate.origin)
      .slice(0, 3)
      .map((candidate) => candidate.origin);
    const orderedOrigins: Array<{ origin: string; saved: boolean }> = [];
    if (savedOrigin) orderedOrigins.push({ origin: savedOrigin, saved: true });
    for (const origin of discoveredOrigins) {
      orderedOrigins.push({ origin, saved: false });
    }
    orderedOrigins.sort((left, right) => {
      const rank = lanOriginRank(left.origin) - lanOriginRank(right.origin);
      if (rank !== 0) return rank;
      if (left.saved !== right.saved) return left.saved ? -1 : 1;
      return 0;
    });
    const seenOrigins = new Set<string>();
    for (const item of orderedOrigins) {
      check();
      const normalized = normalizeOriginOrError(item.origin);
      if (seenOrigins.has(normalized)) continue;
      seenOrigins.add(normalized);
      const verdict = await verifyLanOrigin(
        item.origin,
        trusted,
        verifyCache,
        deps.verifyLan,
      );
      check();
      if (verdict.kind === "certificate") {
        if (!lanVerificationError) {
          lanVerificationError = new Error(
            `局域网节点证书校验失败：${verdict.message}`,
          );
        }
        // A LAN certificate problem must not block the same device's relay.
        continue;
      }
      if (verdict.ok) {
        lanCandidates.push({
          kind: "lan",
          origin: normalized,
          verified: true,
        });
      }
    }
  }

  const candidates = planCandidates({
    shell: isTauri ? "tauri" : "web",
    selectedNode: {
      id: key.harness_id,
      name: label,
      relayEndpoint: options.skipRelay ? null : key.relay_endpoint ?? null,
      localHint: key.local,
      keyId: key.id,
    },
    // Matching sidecar was already tried above; don't repeat it.
    sidecar: null,
    lanCandidates,
  });
  if (candidates.length === 0) {
    if (lastError) throw lastError;
    if (lanVerificationError) throw lanVerificationError;
    throw new Error("暂无可用地址");
  }

  for (const candidate of candidates) {
    check();
    try {
      const connection = await deps.configureNode({
        origin: candidate.origin,
        token: key.token,
        tokenKind: "api",
        harnessId: key.harness_id,
        protocolVersion: 1,
        label,
        local: false,
        source: candidate.kind === "relay" ? "relay" : "lan",
        keyId: key.id,
        relayApiBase: isTauri ? serverUrl : "",
        trustedCa:
          candidate.kind === "lan"
            ? trusted[normalizeOriginOrError(candidate.origin)] ?? null
            : null,
        accountBound: true,
      });
      check();
      if (candidate.kind === "lan") {
        if (connection.trustedCa) {
          void rememberLanTrusted(connection.origin, connection.trustedCa).catch(() => {});
        }
        void rememberLanNode({
          harnessId: key.harness_id,
          name: label,
          origin: connection.origin,
          token: key.token,
        }).catch(() => {});
      }
      return connection;
    } catch (error) {
      if (error instanceof HarnessError && error.code === "stale_connection") throw error;
      lastError = error;
      // Same key/device: LAN transport failures (unpinned proxy, forbidden
      // origin, TLS/certificate or network) may continue to the relay.
      if (candidate.kind === "lan" && isLanRelayFallbackError(error)) continue;
      if (isNetworkFailure(error)) continue;
      // 401 and credential-type 403, identity/protocol and relay failures stay
      // terminal: never swap the key or silently connect another device.
      throw error;
    }
  }
  if (lastError) throw lastError;
  if (lanVerificationError) throw lanVerificationError;
  check();
  throw new Error("暂无可用地址");
}

/** Remember a verified LAN binding for a key chosen from the LAN list. */
export async function rememberLanDevice(
  harnessId: string,
  name: string,
  origin: string,
  token: string,
): Promise<void> {
  await rememberLanNode({ harnessId, name, origin, token }).catch(() => {});
}

export async function forgetLanDeviceBinding(harnessId: string): Promise<void> {
  await forgetStoredLanNode(harnessId).catch(() => {});
}
