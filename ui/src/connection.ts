/**
 * Selected node connection, generation counter and capability derivation.
 *
 * Only the selected node origin ever receives its Bearer key. Switching nodes
 * bumps the generation so stale responses/events can be dropped and object
 * URLs released.
 */

export type ShellKind = "tauri" | "web";
export type NodeCredentialKind = "api" | "bootstrap";

export interface NodeConnection {
  /** Stable node identity (harness_id when known, otherwise normalized origin). */
  id: string;
  label: string;
  /** Normalized origin without a trailing slash. */
  origin: string;
  token: string | null;
  tokenKind: NodeCredentialKind;
  protocolVersion: number;
  capabilities: Record<string, boolean>;
  /** True only for the sidecar on this machine (or explicitly local manual). */
  local: boolean;
  shell: ShellKind;
  /**
   * Local-only management credential issued by the desktop parent or by the
   * `--ensure-key` bootstrap handshake. Never sent to a remote node.
   */
  manageToken?: string | null;
  /** Where the connection came from; used for UI copy. */
  source?: "sidecar" | "manual" | "server" | "lan" | "frp";
  /** Per-origin pinned self-signed certificate PEM (LAN desktop). */
  trustedCa?: string | null;
}

export interface ConnectionChange {
  generation: number;
  connection: NodeConnection | null;
  reason: string;
}

let activeConnection: NodeConnection | null = null;
let generation = 0;
const connectionListeners = new Set<(connection: NodeConnection | null) => void>();
const generationListeners = new Set<(change: ConnectionChange) => void>();

export function detectShell(): ShellKind {
  return typeof window !== "undefined" && "__TAURI_INTERNALS__" in window
    ? "tauri"
    : "web";
}

/** Normalize a user-entered node address to an http(s) origin. */
export function normalizeNodeOrigin(raw: string): string {
  const trimmed = raw.trim();
  if (!trimmed) throw new Error("请输入节点地址");
  let parsed: URL;
  try {
    parsed = new URL(trimmed);
  } catch {
    throw new Error("节点地址无效，需要 http(s) 地址");
  }
  if (parsed.protocol !== "http:" && parsed.protocol !== "https:") {
    throw new Error("节点地址只支持 http 或 https");
  }
  if (parsed.username || parsed.password) {
    throw new Error("节点地址不能包含用户名或密码");
  }
  if (parsed.search || parsed.hash) {
    throw new Error("节点地址不能包含查询参数或片段");
  }
  if (parsed.pathname && parsed.pathname !== "/") {
    throw new Error("节点地址只填写协议、主机和端口");
  }
  return parsed.origin;
}

export function isLoopbackOrigin(origin: string): boolean {
  try {
    const host = new URL(origin).hostname.toLowerCase();
    return host === "127.0.0.1" || host === "localhost" || host === "::1" || host === "[::1]";
  } catch {
    return false;
  }
}

export function getConnection(): NodeConnection | null {
  return activeConnection;
}

export function getConnectionGeneration(): number {
  return generation;
}

export function isNodeConfigured(): boolean {
  return activeConnection !== null;
}

export function nodeHasUsableApiKey(): boolean {
  return Boolean(activeConnection?.token && activeConnection.tokenKind === "api");
}

export function managementTokenForActive(): string | null {
  if (!activeConnection || !activeConnection.local) return null;
  if (activeConnection.manageToken) return activeConnection.manageToken;
  if (activeConnection.tokenKind === "bootstrap") return activeConnection.token;
  return null;
}

/**
 * Two connections address the same node credential when id/origin/token/kind
 * all match. Re-configuring the same identity must not cancel active work.
 */
export function connectionIdentityEqual(
  left: NodeConnection | null,
  right: NodeConnection | null,
): boolean {
  if (!left || !right) return left === right;
  return (
    left.id === right.id &&
    left.origin === right.origin &&
    left.token === right.token &&
    left.tokenKind === right.tokenKind
  );
}

/**
 * Switch the active node. Every real switch increments the generation and
 * notifies listeners so old requests/streams and cached blobs can be
 * cancelled/cleared. Re-applying the same identity only refreshes surface
 * fields (label, manageToken, capabilities) without aborting in-flight work.
 */
export function setNodeConnection(
  next: NodeConnection | null,
  reason = "switch",
): ConnectionChange {
  if (activeConnection && next && connectionIdentityEqual(activeConnection, next)) {
    activeConnection = next;
    const change: ConnectionChange = {
      generation,
      connection: next,
      reason,
    };
    for (const listener of Array.from(connectionListeners)) {
      try {
        listener(next);
      } catch {
        // ignore
      }
    }
    return change;
  }
  generation += 1;
  activeConnection = next;
  const change: ConnectionChange = {
    generation,
    connection: next,
    reason,
  };
  for (const listener of Array.from(generationListeners)) {
    try {
      listener(change);
    } catch {
      // Listener errors must not prevent cleanup elsewhere.
    }
  }
  for (const listener of Array.from(connectionListeners)) {
    try {
      listener(next);
    } catch {
      // ignore
    }
  }
  return change;
}

export function addConnectionListener(
  listener: (connection: NodeConnection | null) => void,
): () => void {
  connectionListeners.add(listener);
  return () => connectionListeners.delete(listener);
}

export function addGenerationListener(
  listener: (change: ConnectionChange) => void,
): () => void {
  generationListeners.add(listener);
  return () => generationListeners.delete(listener);
}

export interface NodeSummary {
  id: string;
  name: string;
  frpEndpoint: string | null;
  localHint: boolean;
}

export type CandidateKind = "sidecar" | "lan" | "frp" | "manual";

export interface ConnectionCandidate {
  kind: CandidateKind;
  origin: string;
  /** Certificate/hostname already verified through a trusted channel. */
  verified: boolean;
}

export interface PlanInput {
  shell: ShellKind;
  selectedNode: NodeSummary;
  /** Sidecar info when the desktop parent spawned its own harness. */
  sidecar: { harnessId: string; origin: string } | null;
  /** Trusted LAN candidates discovered with verified TLS identity. */
  lanCandidates: ConnectionCandidate[];
  manualOrigin?: string | null;
}

/**
 * Deterministic candidate order for one user-selected node (P5):
 * - Web: manual origin if entered, otherwise the node's FRP endpoint. Web never
 *   scans mDNS or touches a desktop sidecar.
 * - Tauri: own matching sidecar on loopback first; then trusted LAN candidates;
 *   then the node's FRP endpoint. An explicit manual origin replaces discovery.
 * Auth/cert/identity failures are terminal and never fall through to a
 * different node; only unreachable/network candidates advance.
 */
export function planCandidates(input: PlanInput): ConnectionCandidate[] {
  if (input.manualOrigin) {
    return [
      {
        kind: "manual",
        origin: input.manualOrigin,
        verified: false,
      },
    ];
  }
  const candidates: ConnectionCandidate[] = [];
  if (input.shell === "tauri" && input.sidecar) {
    if (
      input.sidecar.harnessId === input.selectedNode.id ||
      (input.selectedNode.localHint && isLoopbackOrigin(input.sidecar.origin))
    ) {
      candidates.push({
        kind: "sidecar",
        origin: input.sidecar.origin,
        verified: true,
      });
    }
  }
  if (input.shell === "tauri") {
    for (const candidate of input.lanCandidates) {
      if (
        candidate.kind === "lan" &&
        candidate.verified &&
        !candidates.some((seen) => seen.origin === candidate.origin)
      ) {
        candidates.push(candidate);
      }
    }
  }
  const frp = input.selectedNode.frpEndpoint;
  if (frp) {
    try {
      const origin = normalizeNodeOrigin(frp);
      if (!candidates.some((seen) => seen.origin === origin)) {
        candidates.push({ kind: "frp", origin, verified: true });
      }
    } catch {
      // Invalid/placeholder endpoints are ignored, never silently guessed.
    }
  }
  return candidates;
}

/**
 * A LAN node remembered by `harness_id` (Wi-Fi-password semantics): the key is
 * reused for the same node even if its mDNS port/origin changed.
 */
export interface SavedLanNode {
  harnessId: string;
  name: string;
  origin: string;
  token: string;
}

export const LAN_NODES_PREFIX = "xgrass.lan_nodes";
export const LAN_NODES_PREF_KEY = "lan_nodes";
export const LAN_TRUSTED_PREFIX = "xgrass.lan_trusted";
export const LAN_TRUSTED_PREF_KEY = "lan_trusted";

export function parseLanNodes(raw: string | null | undefined): SavedLanNode[] {
  if (!raw) return [];
  try {
    const parsed: unknown = JSON.parse(raw);
    if (!Array.isArray(parsed)) return [];
    const seen = new Set<string>();
    const result: SavedLanNode[] = [];
    for (const item of parsed) {
      if (!item || typeof item !== "object") continue;
      const record = item as Record<string, unknown>;
      const harnessId =
        typeof record.harnessId === "string"
          ? record.harnessId.trim()
          : typeof record.harness_id === "string"
            ? record.harness_id.trim()
            : "";
      const name = typeof record.name === "string" ? record.name.trim() : "";
      const origin = typeof record.origin === "string" ? record.origin.trim() : "";
      const token = typeof record.token === "string" ? record.token.trim() : "";
      if (!harnessId || !origin || !token || seen.has(harnessId)) continue;
      seen.add(harnessId);
      result.push({ harnessId, name: name || origin, origin, token });
    }
    return result;
  } catch {
    return [];
  }
}

/** Insert or replace one LAN node, always keyed by `harnessId` (never origin). */
export function upsertLanNode(
  nodes: SavedLanNode[],
  entry: SavedLanNode,
): SavedLanNode[] {
  const harnessId = entry.harnessId.trim();
  const origin = entry.origin.trim();
  const token = entry.token.trim();
  if (!harnessId || !origin || !token) return nodes;
  const next: SavedLanNode = {
    harnessId,
    name: entry.name.trim() || origin,
    origin,
    token,
  };
  const index = nodes.findIndex((node) => node.harnessId === harnessId);
  if (index === -1) return [...nodes, next];
  const copy = nodes.slice();
  copy[index] = next;
  return copy;
}

export function forgetLanNode(
  nodes: SavedLanNode[],
  harnessId: string,
): SavedLanNode[] {
  return nodes.filter((node) => node.harnessId !== harnessId);
}

export function findLanNode(
  nodes: SavedLanNode[],
  harnessId: string,
): SavedLanNode | undefined {
  return nodes.find((node) => node.harnessId === harnessId);
}

export function parseLanTrusted(raw: string | null | undefined): Record<string, string> {
  if (!raw) return {};
  try {
    const parsed: unknown = JSON.parse(raw);
    if (!parsed || typeof parsed !== "object" || Array.isArray(parsed)) return {};
    const trusted: Record<string, string> = {};
    for (const [origin, pem] of Object.entries(parsed as Record<string, unknown>)) {
      if (typeof pem !== "string") continue;
      const key = origin.trim();
      const value = pem.trim();
      if (!key || !value) continue;
      trusted[key] = value;
    }
    return trusted;
  } catch {
    return {};
  }
}

export function withLanTrusted(
  trusted: Record<string, string>,
  origin: string,
  pem: string,
): Record<string, string> {
  return { ...trusted, [origin.trim()]: pem.trim() };
}

export interface LanCandidateState {
  id: string;
  name: string;
  version: string;
  origin: string;
  /** Consecutive mDNS rounds where this node did not appear. */
  misses: number;
}

export interface LanScanRule {
  /** Rows that must not disappear (being connected, or key dialog open). */
  preserveIds?: Iterable<string>;
  /** Remove after this many consecutive missed rounds (default 2). */
  maxMisses?: number;
}

/**
 * Merge one mDNS discovery round by `harness_id`: new nodes are inserted,
 * existing nodes refresh name/origin, and nodes absent for `maxMisses`
 * consecutive rounds are dropped unless preserved.
 */
/** A LAN connection stays in the group even when the current mDNS round missed it. */
export function lanCandidateFromConnection(
  connection: NodeConnection | null | undefined,
): LanCandidateState | null {
  if (!connection || connection.source !== "lan") return null;
  const id = connection.id.trim();
  const origin = connection.origin.trim();
  if (!id || !origin) return null;
  return {
    id,
    name: connection.label.trim() || origin,
    version: "",
    origin,
    misses: 0,
  };
}

export interface ServerDeviceRow<T extends { harness_id?: string | null }> {
  key: T;
}

/**
 * Account devices shown under Server. This computer is listed in 「这台电脑」
 * and is omitted here even when it is the only claimed node.
 */
export function visibleServerRows<T extends { harness_id?: string | null }>(
  keys: readonly T[],
  localIds: Iterable<string | null | undefined>,
): ServerDeviceRow<T>[] {
  const local = new Set<string>();
  for (const id of localIds) {
    const trimmed = id?.trim();
    if (trimmed) local.add(trimmed);
  }
  const seen = new Set<string>();
  const rows: ServerDeviceRow<T>[] = [];
  for (const key of keys) {
    const id = key.harness_id?.trim();
    if (!id || local.has(id) || seen.has(id)) continue;
    seen.add(id);
    rows.push({ key });
  }
  return rows;
}

export function lanCandidateFromSaved(node: SavedLanNode): LanCandidateState {
  return {
    id: node.harnessId,
    name: node.name.trim() || node.origin,
    version: "",
    origin: node.origin,
    misses: 0,
  };
}

/**
 * LAN group rows: the live connection first, then this scan, then remembered
 * nodes that mDNS has not advertised yet.
 */
export function visibleLanRows(input: {
  candidates: LanCandidateState[];
  connection?: NodeConnection | null;
  saved?: readonly SavedLanNode[];
  sidecarId?: string | null;
  sidecarOrigin?: string | null;
}): LanCandidateState[] {
  const seen = new Set<string>();
  const rows: LanCandidateState[] = [];
  const take = (row: LanCandidateState) => {
    if (!row.id || !row.origin) return;
    if (row.id === input.sidecarId || row.origin === input.sidecarOrigin) return;
    if (seen.has(row.id)) return;
    seen.add(row.id);
    rows.push(row);
  };
  const connected = lanCandidateFromConnection(input.connection ?? null);
  if (connected) take(connected);
  for (const candidate of input.candidates) take(candidate);
  for (const saved of input.saved ?? []) take(lanCandidateFromSaved(saved));
  return rows;
}

export function mergeLanScan(
  existing: LanCandidateState[],
  discovered: Array<{ id: string; name: string; version: string; origin: string }>,
  rule: LanScanRule = {},
): LanCandidateState[] {
  const maxMisses = rule.maxMisses ?? 2;
  const preserve = new Set(rule.preserveIds ?? []);
  const incoming = new Map<string, { id: string; name: string; version: string; origin: string }>();
  for (const candidate of discovered) {
    const id = candidate.id.trim();
    const origin = candidate.origin.trim();
    if (!id || !origin || incoming.has(id)) continue;
    incoming.set(id, {
      id,
      name: candidate.name.trim() || origin,
      version: candidate.version.trim(),
      origin,
    });
  }
  const next: LanCandidateState[] = [];
  for (const current of existing) {
    const fresh = incoming.get(current.id);
    if (fresh) {
      next.push({
        ...current,
        name: fresh.name,
        version: fresh.version,
        origin: fresh.origin,
        misses: 0,
      });
      incoming.delete(current.id);
      continue;
    }
    const misses = current.misses + 1;
    if (preserve.has(current.id) || misses < maxMisses) {
      next.push({ ...current, misses });
    }
  }
  for (const fresh of incoming.values()) {
    next.push({ ...fresh, misses: 0 });
  }
  return next;
}

export interface ShellCapabilities {
  windowControls: boolean;
  autostart: boolean;
  screenshotHotkey: boolean;
  scanLan: boolean;
  sidecar: boolean;
  desktopPreferences: boolean;
  secureStore: boolean;
  /** Open/reveal a path on this machine (never a remote node's path). */
  openLocalPath: boolean;
  revealLocalPath: boolean;
  readDroppedLocalFile: boolean;
  openExternalUrl: boolean;
  apps: boolean;
  remoteApps: boolean;
  pty: boolean;
  browser: boolean;
  cua: boolean;
  nodeConfig: boolean;
  canManageKeys: boolean;
  serverAccount: boolean;
}

/**
 * Effective capabilities combine shell, local/remote relationship and the
 * node's declared capabilities. Remote Tauri windows never hand node paths to
 * the local shell, and Web hides every desktop-only feature.
 */
export function deriveCapabilities(
  shell: ShellKind,
  connection: NodeConnection | null,
): ShellCapabilities {
  const isTauri = shell === "tauri";
  const local = Boolean(connection?.local);
  const declared = connection?.capabilities ?? {};
  const nodeFlag = (name: string, fallback: boolean) =>
    typeof declared[name] === "boolean" ? Boolean(declared[name]) : fallback;
  return {
    windowControls: isTauri,
    autostart: isTauri,
    screenshotHotkey: isTauri,
    scanLan: isTauri,
    sidecar: isTauri,
    desktopPreferences: isTauri,
    secureStore: isTauri,
    openLocalPath: isTauri && local,
    revealLocalPath: isTauri && local,
    readDroppedLocalFile: isTauri,
    openExternalUrl: isTauri,
    apps: Boolean(connection) && nodeFlag("apps", true),
    remoteApps: Boolean(connection) && nodeFlag("apps_remote", true),
    pty: Boolean(connection) && nodeFlag("pty", true),
    browser: Boolean(connection) && nodeFlag("browser", true),
    cua: Boolean(connection) && nodeFlag("cua", true),
    nodeConfig: Boolean(connection),
    canManageKeys:
      Boolean(connection) &&
      local &&
      Boolean(connection?.manageToken || connection?.tokenKind === "bootstrap"),
    serverAccount: true,
  };
}
