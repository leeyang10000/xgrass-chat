/**
 * Shared account-device connection logic used by login, startup restore,
 * manual device switching and Android-aligned flows.
 */
import * as desktop from "./desktopBridge.ts";
import type { LanVerifyResult, SidecarInfo } from "./desktopBridge.ts";
import { transport } from "./transport.ts";
import { HarnessError } from "./harnessClient.ts";
import type { ClaimedKey } from "./serverClient.ts";
import {
  deviceDisplayName,
  planCandidates,
  type ConnectionCandidate,
  type NodeConnection,
} from "./connection.ts";
import { forgetStoredLanNode, loadLanTrusted, rememberLanNode } from "./lanNodes.ts";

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
    const verdict = await desktop.lanVerify(normalized, caPem);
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
      const connection = await transport.configureNode({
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
  if (isTauri) {
    const trusted = await loadLanTrusted().catch(() => ({}));
    check();
    const discovered = await withTimeout(
      desktop.lanDiscover().catch(() => []),
      options.lanWaitMs ?? 3000,
      [],
    );
    check();
    const verifyCache = new Map<string, LanVerifyResult>();
    const matching = discovered
      .filter((candidate) => candidate.id === key.harness_id && candidate.origin)
      .slice(0, 3);
    for (const candidate of matching) {
      check();
      const verdict = await verifyLanOrigin(candidate.origin, trusted, verifyCache);
      check();
      if (verdict.kind === "certificate") {
        throw new Error(`局域网节点证书校验失败，已停止连接：${verdict.message}`);
      }
      if (verdict.ok) {
        lanCandidates.push({
          kind: "lan",
          origin: normalizeOriginOrError(candidate.origin),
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
      relayEndpoint: key.relay_endpoint ?? null,
      localHint: key.local,
      keyId: key.id,
    },
    // Matching sidecar was already tried above; don't repeat it.
    sidecar: null,
    lanCandidates,
  });
  if (candidates.length === 0) {
    if (lastError) throw lastError;
    throw new Error("暂无可用地址");
  }

  const trusted: Record<string, string> = isTauri
    ? await loadLanTrusted().catch(() => ({}))
    : {};
  check();
  for (const candidate of candidates) {
    check();
    try {
      const connection = await transport.configureNode({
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
      return connection;
    } catch (error) {
      if (error instanceof HarnessError && error.code === "stale_connection") throw error;
      lastError = error;
      if (isNetworkFailure(error) && candidate.kind === "lan") {
        throw new Error(
          "局域网节点的 TLS 证书不被当前 WebView 信任或连接中断，未回退到其他节点。",
        );
      }
      if (isNetworkFailure(error)) continue;
      // Auth, identity, protocol, certificate or relay failures are terminal.
      throw error;
    }
  }
  if (lastError) throw lastError;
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
