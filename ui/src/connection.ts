/**
 * Selected node connection, generation counter and capability derivation.
 *
 * Only the selected node origin ever receives its Bearer key. Switching nodes
 * bumps the generation so stale responses/events can be dropped and object
 * URLs released.
 */

export type ShellKind = "tauri" | "web";
export type NodeCredentialKind = "api" | "bootstrap" | "open";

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
  source?: "sidecar" | "manual" | "server" | "lan" | "relay";
  /** Per-origin pinned self-signed certificate PEM (LAN desktop). */
  trustedCa?: string | null;
  /** Key id bound to a Server relay access session (never persisted in URLs). */
  keyId?: string | null;
  /** Server API base used only for short-lived relay access tickets. */
  relayApiBase?: string | null;
  /** Harness id verified from Server claim; used for relay access binding. */
  harnessId?: string | null;
  /** True for a connection established from a verified Server account key. */
  accountBound?: boolean;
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

/** Default trusted deployment host for public node bases (`https://<host>/n/<label>`). */
export const DEFAULT_NODE_DOMAIN_SUFFIX = "chat-nodes.example.com";

function configuredNodeSuffix(explicit?: string | null): string {
  if (explicit && explicit.trim()) return explicit.trim().toLowerCase().replace(/^\.+|\.+$/g, "");
  const env = (import.meta as unknown as { env?: Record<string, string | undefined> }).env;
  const configured = env?.VITE_XGRASS_NODE_DOMAIN_SUFFIX;
  if (configured && configured.trim()) {
    return configured.trim().toLowerCase().replace(/^\.+|\.+$/g, "");
  }
  return DEFAULT_NODE_DOMAIN_SUFFIX;
}

const DNS_LABEL = /^[a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?$/;

/**
 * Trusted deployment policy for public relay node bases:
 * - HTTPS only, default port, no userinfo/query/fragment;
 * - exact configured host (default `chat-nodes.example.com`, env
 *   `VITE_XGRASS_NODE_DOMAIN_SUFFIX` is the exact host now);
 * - path exactly `/n/<single-lowercase-dns-label>` (optional trailing slash).
 * Returns the normalized base without a trailing slash, or null.
 */
export function normalizeTrustedNodeOrigin(
  raw: string,
  suffix?: string | null,
): string | null {
  const trimmed = raw.trim();
  if (!trimmed) return null;
  let parsed: URL;
  try {
    parsed = new URL(trimmed);
  } catch {
    return null;
  }
  if (parsed.protocol !== "https:") return null;
  if (parsed.username || parsed.password) return null;
  if (parsed.search || parsed.hash) return null;
  if (parsed.port) return null;
  const host = parsed.hostname.toLowerCase();
  const expectedHost = configuredNodeSuffix(suffix);
  if (!expectedHost || host !== expectedHost) return null;
  const withoutScheme = trimmed.includes("://")
    ? trimmed.slice(trimmed.indexOf("://") + 3)
    : "";
  const slash = withoutScheme.indexOf("/");
  const rawPath = slash >= 0 ? withoutScheme.slice(slash) : "";
  if (
    rawPath
      .split("/")
      .some(
        (segment) =>
          segment === "." ||
          segment === ".." ||
          segment.toLowerCase() === "%2e" ||
          segment.toLowerCase() === "%2e%2e",
      )
  ) {
    return null;
  }
  const path = parsed.pathname;
  if (!path.startsWith("/n/")) return null;
  let label = path.slice("/n/".length);
  if (label.endsWith("/")) label = label.slice(0, -1);
  if (!label || label.includes("/") || !DNS_LABEL.test(label)) return null;
  return `https://${host}/n/${label}`;
}

export function isTrustedNodeOrigin(raw: string, suffix?: string | null): boolean {
  return normalizeTrustedNodeOrigin(raw, suffix) !== null;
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

/** Chat is allowed with a verified API key or an open LAN (no user keys yet). */
export function connectionAllowsChat(
  connection: NodeConnection | null | undefined,
): boolean {
  if (!connection || connection.tokenKind === "bootstrap") return false;
  if (connection.tokenKind === "open") return true;
  return Boolean(connection.tokenKind === "api" && connection.token);
}

export interface AccountSelectionInput {
  keys: ReadonlyArray<{ harness_id?: string | null }>;
  lastDeviceId?: string | null;
  /** Harness id reported by the local sidecar, when available. */
  localHarnessId?: string | null;
  /** Local registration state; null/undefined means it could not be checked. */
  localEnrolled?: boolean | null;
  canManageLocal?: boolean;
  isDesktop?: boolean;
}

export type AccountSelectionDecision =
  | { kind: "connect"; harnessId: string; source: "history" | "local" }
  | { kind: "enroll-local"; harnessId: string }
  | { kind: "choose"; reason: "history-missing" | "no-local-match"; targetHarnessId?: string }
  | { kind: "no-device" };

/**
 * Pure account-device target resolution shared by restore tests:
 * - Saved history is exact; if its authorization disappeared, ask the user
 *   instead of silently switching to another device (even if only one remains).
 * - No history on desktop defaults to the local service's harness_id; a
 *   first-time unenrolled local node may enroll once, but an already-enrolled
 *   node without a matching key never enrolls again or rebinds automatically.
 */
export function planAccountDeviceSelection(
  input: AccountSelectionInput,
): AccountSelectionDecision {
  const keys = input.keys;
  const hasKey = (harnessId: string) =>
    keys.some((key) => (key.harness_id ?? "").trim() === harnessId);
  const history = input.lastDeviceId?.trim() || "";
  if (history) {
    if (hasKey(history)) return { kind: "connect", harnessId: history, source: "history" };
    return { kind: "choose", reason: "history-missing", targetHarnessId: history };
  }
  const localId = input.localHarnessId?.trim() || "";
  if (input.isDesktop && localId) {
    if (hasKey(localId)) return { kind: "connect", harnessId: localId, source: "local" };
    if (input.localEnrolled === false && input.canManageLocal) {
      return { kind: "enroll-local", harnessId: localId };
    }
    return { kind: "choose", reason: "no-local-match", targetHarnessId: localId };
  }
  if (keys.length > 0) return { kind: "choose", reason: "no-local-match" };
  return { kind: "no-device" };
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
  relayEndpoint: string | null;
  localHint: boolean;
  keyId?: string | null;
}

export type CandidateKind = "sidecar" | "lan" | "relay" | "manual";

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
  /** Override trusted relay node suffix for deployment policy/tests. */
  trustedNodeSuffix?: string | null;
}

/**
 * Deterministic candidate order for one user-selected node (P5):
 * - Web: manual origin if entered, otherwise the node's relay endpoint. Web never
 *   scans mDNS or touches a desktop sidecar.
 * - Tauri: own matching sidecar on loopback first; then trusted LAN candidates;
 *   then the node's relay endpoint. An explicit manual origin replaces discovery.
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
  const relay = input.selectedNode.relayEndpoint;
  if (relay) {
    const origin = normalizeTrustedNodeOrigin(relay, input.trustedNodeSuffix);
    if (origin && !candidates.some((seen) => seen.origin === origin)) {
      candidates.push({ kind: "relay", origin, verified: true });
    }
    // Invalid, untrusted or legacy endpoints are ignored, never guessed.
  }
  return candidates;
}

export type ClaimedKeyConnectionState =
  | "ready"
  | "connecting"
  | "offline"
  | "disabled"
  | "unknown";

/** Derive UI state for an account device without guessing relay enablement. */
export function claimedKeyConnectionState(
  key: {
    relay_endpoint?: string | null;
    relay_status?: string | null;
    /** Legacy FRP fields are ignored: old endpoints are never candidates. */
    frp_endpoint?: string | null;
    frp_status?: string | null;
  },
  suffix?: string | null,
): ClaimedKeyConnectionState {
  const status = key.relay_status;
  if (key.relay_endpoint) {
    if (!isTrustedNodeOrigin(key.relay_endpoint, suffix)) return "unknown";
    return status === "ready" || status == null ? "ready" : "unknown";
  }
  switch (status) {
    case "ready":
      // A ready status without a valid endpoint is never used blindly.
      return key.relay_endpoint === null ? "connecting" : "unknown";
    case "connecting":
      return "connecting";
    case "offline":
    case "revoked":
      return "offline";
    case "disabled":
    case "unsupported":
      return "disabled";
    default:
      return "unknown";
  }
}

/**
 * True only when a claimed key has a trusted relay endpoint with status ready
 * (or absent legacy status). Connecting/offline/disabled and untrusted origins
 * are all false; Web has no sidecar/LAN fallback so it must not try them.
 */
export function claimedKeyIsRelayReady(
  key: { relay_endpoint?: string | null; relay_status?: string | null },
  suffix?: string | null,
): boolean {
  return claimedKeyConnectionState(key, suffix) === "ready";
}

/**
 * Friendlier copy for a device connect failure caused by having no usable
 * remote address; desktop can fall back to the local sidecar row, web cannot.
 */
export function deviceConnectErrorCopy(
  message: string,
  isTauri: boolean,
): { zh: string; en: string } | null {
  if (!message.includes("暂无可用地址")) return null;
  return isTauri
    ? {
        zh: "该设备还没有可用的远程地址；本机请点带本机标记的那一行，或选择其他连接方式。",
        en: "This device has no usable remote address yet; for this computer, choose the row marked local, or use another connection way.",
      }
    : {
        zh: "Web 只能走公网中继。请在那台电脑打开「允许远程访问」，并等到「可连接」；若桌面端显示「服务器未授权」，需要管理员打开 Server 中继。手填仅当浏览器能直连该 HTTPS 地址时可用。",
        en: 'Web can only use the public relay. Turn on "Allow remote access" on that computer and wait until it is ready; if the desktop shows "Server denied", an admin must enable Server relay. Manual entry works only if the browser can reach that HTTPS origin.',
      };
}

/** Account + current harness for chrome that used to show only the node label. */
export function connectionChromeIdentity(input: {
  email?: string | null;
  deviceLabel?: string | null;
  sourceText?: string | null;
  unsignedLabel?: string | null;
  disconnectedLabel: string;
  connected: boolean;
}): { primary: string; secondary: string | null; secondaryIsStatus: boolean } {
  const email = input.email?.trim() || null;
  const device = input.deviceLabel?.trim() || null;
  const source = input.sourceText?.trim() || null;
  const unsigned = input.unsignedLabel?.trim() || null;
  if (email) {
    return {
      primary: email,
      secondary: source || (input.connected ? device : input.disconnectedLabel),
      secondaryIsStatus: true,
    };
  }
  if (unsigned) {
    return {
      primary: unsigned,
      secondary: source || (input.connected ? device : input.disconnectedLabel),
      secondaryIsStatus: true,
    };
  }
  if (device) {
    return {
      primary: device,
      secondary: source || (input.connected ? null : input.disconnectedLabel),
      secondaryIsStatus: Boolean(source) || !input.connected,
    };
  }
  if (input.connected && source) {
    return { primary: source, secondary: null, secondaryIsStatus: true };
  }
  return { primary: input.disconnectedLabel, secondary: null, secondaryIsStatus: true };
}

/** Short label for how the current node session is actually connected. */
export function connectionSourceCopy(
  connection: Pick<NodeConnection, "source" | "local"> | null | undefined,
): { zh: string; en: string } | null {
  if (!connection) return null;
  switch (connection.source) {
    case "sidecar":
      return { zh: "本机", en: "Local" };
    case "lan":
      return { zh: "局域网", en: "LAN" };
    case "relay":
      return { zh: "中继", en: "Relay" };
    case "manual":
      return { zh: "直连", en: "Direct" };
    case "server":
      return { zh: "账号", en: "Account" };
    default:
      return connection.local
        ? { zh: "本机", en: "Local" }
        : { zh: "远程", en: "Remote" };
  }
}

/** Display copy for a remote account device's relay-derived state. */
export function claimedKeyStatusCopy(state: ClaimedKeyConnectionState): {
  zh: string;
  en: string;
} {
  switch (state) {
    case "ready":
      return { zh: "可连接", en: "Available" };
    case "connecting":
      return { zh: "连接中", en: "Connecting" };
    case "offline":
      return { zh: "不在线", en: "Offline" };
    case "disabled":
      return { zh: "不在线", en: "Offline" };
    default:
      return { zh: "暂无可用地址", en: "No usable address" };
  }
}

/**
 * Device display name: prefer the Server-reported device name over generic key
 * names ("Default"). Duplicate names are disambiguated by the harness id tail.
 */
export function deviceDisplayName(
  key: { harness_id?: string | null; harness_name?: string | null; name?: string | null },
  allKeys: ReadonlyArray<{
    harness_id?: string | null;
    harness_name?: string | null;
    name?: string | null;
  }> = [],
): string {
  const baseFor = (item: { harness_name?: string | null; name?: string | null }) =>
    (item.harness_name ?? "").trim() || (item.name ?? "").trim() || "Xgrass Node";
  const base = baseFor(key);
  const duplicates = allKeys.filter((item) => baseFor(item) === base);
  if (duplicates.length <= 1) return base;
  const id = (key.harness_id ?? "").trim();
  const tail = id.length > 6 ? id.slice(-6) : id;
  return tail ? `${base} · ${tail}` : base;
}

/**
 * A LAN node remembered by `harness_id` (Wi-Fi-password semantics): the key is
 * reused for the same node even if its mDNS port/origin changed.
 */
export interface AccountKeyLike {
  id?: string;
  harness_id?: string | null;
  harness_name?: string | null;
  name?: string | null;
  relay_endpoint?: string | null;
  relay_status?: string | null;
  frp_endpoint?: string | null;
  frp_status?: string | null;
  added_at?: string | null;
}

/**
 * One row per device (`harness_id`): prefer the most connectable key while
 * keeping server key order for ties. Key-management lists must stay raw.
 */
export function dedupeAccountKeys<T extends AccountKeyLike>(
  keys: readonly T[],
  suffix?: string | null,
): T[] {
  const byId = new Map<string, T>();
  const rank = (key: T): number => {
    const state = claimedKeyConnectionState(key, suffix);
    return state === "ready"
      ? 0
      : state === "connecting"
        ? 1
        : state === "unknown"
          ? 2
          : state === "offline"
            ? 3
            : 4;
  };
  for (const key of keys) {
    const id = (key.harness_id ?? "").trim();
    if (!id) continue;
    const existing = byId.get(id);
    if (!existing || rank(key) < rank(existing)) byId.set(id, key);
  }
  return Array.from(byId.values());
}

export interface AccountKeyConnectableOptions {
  isTauri?: boolean;
  localHarnessId?: string | null;
  sidecarReady?: boolean;
  lanHarnessIds?: Iterable<string>;
  suffix?: string | null;
}

/** Actual account-device reachability: ready relay, or desktop local/LAN. */
export function accountKeyIsConnectable(
  key: AccountKeyLike,
  options: AccountKeyConnectableOptions = {},
): boolean {
  if (claimedKeyIsRelayReady(key, options.suffix)) return true;
  if (!options.isTauri) return false;
  const id = (key.harness_id ?? "").trim();
  if (!id) return false;
  if (
    options.sidecarReady &&
    id === (options.localHarnessId ?? "").trim()
  ) {
    return true;
  }
  if (options.lanHarnessIds) {
    for (const candidate of options.lanHarnessIds) {
      if (candidate.trim() === id) return true;
    }
  }
  return false;
}

function parseAddedAt(value: string | null | undefined): number | null {
  if (!value) return null;
  const parsed = Date.parse(value);
  return Number.isFinite(parsed) ? parsed : null;
}

function compareDeviceOrder(
  a: { id: string; addedAt?: string | null; connectable: boolean },
  b: { id: string; addedAt?: string | null; connectable: boolean },
): number {
  if (a.connectable !== b.connectable) return a.connectable ? -1 : 1;
  const left = parseAddedAt(a.addedAt);
  const right = parseAddedAt(b.addedAt);
  if (left !== null && right !== null && left !== right) return right - left;
  if (left !== null && right === null) return -1;
  if (left === null && right !== null) return 1;
  if (a.id !== b.id) return a.id < b.id ? -1 : 1;
  return 0;
}

/**
 * Display-only order: connectable devices first, then newest `added_at`;
 * missing/invalid time goes last within its group, ties use device id.
 */
export function orderAccountKeys<T extends AccountKeyLike>(
  keys: readonly T[],
  options: {
    isConnectable?: (key: T) => boolean;
    suffix?: string | null;
  } = {},
): T[] {
  const isConnectable =
    options.isConnectable ??
    ((key: T) => claimedKeyIsRelayReady(key, options.suffix));
  return keys
    .map((key, index) => ({
      id: (key.harness_id ?? "").trim(),
      addedAt: key.added_at,
      connectable: isConnectable(key),
      index,
      key,
    }))
    .sort((a, b) => compareDeviceOrder(a, b) || a.index - b.index)
    .map((entry) => entry.key);
}

export interface SavedLanNode {
  harnessId: string;
  name: string;
  origin: string;
  token: string;
  /** First-saved time; absent on legacy records and unsaved discoveries. */
  addedAt?: string;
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
      const rawAddedAt =
        typeof record.addedAt === "string"
          ? record.addedAt
          : typeof record.added_at === "string"
            ? record.added_at
            : "";
      const addedAt = rawAddedAt.trim();
      if (!harnessId || !origin || !token || seen.has(harnessId)) continue;
      seen.add(harnessId);
      result.push({
        harnessId,
        name: name || origin,
        origin,
        token,
        ...(addedAt ? { addedAt } : {}),
      });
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
  const index = nodes.findIndex((node) => node.harnessId === harnessId);
  const existing = index === -1 ? undefined : nodes[index];
  const addedAt = existing
    ? existing.addedAt
    : entry.addedAt?.trim() || new Date().toISOString();
  const next: SavedLanNode = {
    harnessId,
    name: entry.name.trim() || origin,
    origin,
    token,
    ...(addedAt ? { addedAt } : {}),
  };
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
  /** First-saved time when this node has a remembered LAN key. */
  addedAt?: string;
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
    ...(node.addedAt ? { addedAt: node.addedAt } : {}),
  };
}

/**
 * LAN group rows: the live connection, then this scan, then remembered nodes
 * not advertised right now. Ordering stays inside this group: connected or
 * currently discovered rows first, then newest first-saved time.
 */
export function visibleLanRows(input: {
  candidates: LanCandidateState[];
  connection?: NodeConnection | null;
  saved?: readonly SavedLanNode[];
  sidecarId?: string | null;
  sidecarOrigin?: string | null;
}): LanCandidateState[] {
  const seen = new Set<string>();
  const savedById = new Map<string, SavedLanNode>();
  for (const saved of input.saved ?? []) savedById.set(saved.harnessId, saved);
  const ranked: Array<{
    row: LanCandidateState;
    index: number;
    connectable: boolean;
  }> = [];
  const take = (row: LanCandidateState, connectable: boolean) => {
    if (!row.id || !row.origin) return;
    if (row.id === input.sidecarId || row.origin === input.sidecarOrigin) return;
    if (seen.has(row.id)) return;
    seen.add(row.id);
    const saved = savedById.get(row.id);
    const addedAt = row.addedAt ?? saved?.addedAt;
    ranked.push({
      row: addedAt ? { ...row, addedAt } : row,
      index: ranked.length,
      connectable,
    });
  };
  const connected = lanCandidateFromConnection(input.connection ?? null);
  if (connected) take(connected, true);
  for (const candidate of input.candidates) take(candidate, candidate.misses === 0);
  for (const saved of input.saved ?? []) take(lanCandidateFromSaved(saved), false);
  ranked.sort(
    (a, b) =>
      compareDeviceOrder(
        { id: a.row.id, addedAt: a.row.addedAt, connectable: a.connectable },
        { id: b.row.id, addedAt: b.row.addedAt, connectable: b.connectable },
      ) || a.index - b.index,
  );
  return ranked.map((entry) => entry.row);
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
  /** OS-level mic capture in the desktop GUI process (no webview fallback). */
  nativeDictation: boolean;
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
    nativeDictation: isTauri,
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
