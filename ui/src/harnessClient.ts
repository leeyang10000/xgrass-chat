/**
 * Harness node data-plane client.
 *
 * - Only the selected node origin receives its node Bearer token.
 * - Redirects are rejected (no credential forwarding across origins).
 * - Account cookies are never sent (credentials: "omit").
 * - A generation guard drops late responses after switching nodes.
 * - SSE is consumed with fetch + ReadableStream so the Authorization header can
 *   be attached (native EventSource cannot send headers).
 */
import type {
  AppListPayload,
  ChatEvent,
  HistoryPayload,
  Meta,
} from "./types";
import { normalizeAppListPayload } from "./apps.ts";
import {
  diagRequest,
  jsonTopType,
  utf8ByteLength,
  type DiagJsonTopType,
  type DiagReadResult,
} from "./sessionDiagnostics.ts";
import * as desktop from "./desktopBridge.ts";
import {
  addGenerationListener,
  getConnection,
  getConnectionGeneration,
  isNodeConfigured,
  type NodeConnection,
} from "./connection.ts";
import {
  DEV_DEFAULT_SERVER_URL,
  RELEASE_SERVER_URL,
  resolveServerUrl,
} from "./serverClient.ts";
import {
  getSessionStateVersion,
  loadBoundServerSession,
} from "./serverSession.ts";

export interface RelayAccessBinding {
  origin: string;
  harnessId: string;
  keyId: string;
  relayApiBase?: string | null;
}

interface RelayTicket {
  key: string;
  binding: RelayAccessBinding;
  id: string;
  token: string;
  renewAtMs: number;
  expiresAtMs: number;
  timer: ReturnType<typeof setTimeout> | null;
}

let activeRelayTicket: RelayTicket | null = null;
let relayTicketInFlight: { key: string; promise: Promise<RelayTicket> } | null = null;

function relayCookie(name: string): string | null {
  if (typeof document === "undefined" || !document.cookie) return null;
  for (const part of document.cookie.split(";")) {
    const [key, ...rest] = part.trim().split("=");
    if (key === name) return decodeURIComponent(rest.join("="));
  }
  return null;
}

async function relayApiBase(binding: RelayAccessBinding): Promise<string> {
  if (binding.relayApiBase !== undefined && binding.relayApiBase !== null) {
    return binding.relayApiBase.trim().replace(/\/+$/, "");
  }
  if (!desktop.isTauri) return "";
  const env = (import.meta as unknown as { env?: { PROD?: boolean } }).env;
  const stored = env?.PROD
    ? null
    : await desktop.prefGet("server_url").catch(() => null);
  return resolveServerUrl({
    isDesktop: true,
    isRelease: Boolean(env?.PROD),
    storedPref: stored,
    releaseUrl: RELEASE_SERVER_URL,
    devDefaultUrl: DEV_DEFAULT_SERVER_URL,
  });
}

function relayBindingKey(binding: RelayAccessBinding, base: string): string {
  return `${base}|${binding.origin}|${binding.harnessId}|${binding.keyId}`;
}

let relayTokenCache: { base: string; version: number; token: string | null } | null = null;

function isReleaseBuild(): boolean {
  const env = (import.meta as unknown as { env?: { PROD?: boolean } }).env;
  return Boolean(env?.PROD);
}

/**
 * Background relay helpers must not repeatedly prompt for keychain access when
 * a read was denied: cache the result for the current session-state version
 * (saves/clears/manual retry bump it) and coalesce concurrent reads through
 * `loadBoundServerSession`.
 */
async function relayServerToken(base: string): Promise<string | null> {
  const version = getSessionStateVersion();
  if (relayTokenCache && relayTokenCache.base === base && relayTokenCache.version === version) {
    return relayTokenCache.token;
  }
  let token: string | null = null;
  try {
    const result = await loadBoundServerSession(base, { isRelease: isReleaseBuild() });
    token = result.status === "ok" ? result.session.token : null;
  } catch {
    token = null;
  }
  if (getSessionStateVersion() === version) {
    relayTokenCache = { base, version, token };
  }
  return token;
}

async function relayAuth(
  method: string,
  base: string,
): Promise<{ headers: Record<string, string>; credentials: RequestCredentials }> {
  const headers: Record<string, string> = { Accept: "application/json" };
  if (desktop.isTauri) {
    const token = await relayServerToken(base);
    if (token) headers.Authorization = `Bearer ${token}`;
    return { headers, credentials: "omit" };
  }
  const csrf = relayCookie("xg_csrf");
  if (csrf && method !== "GET" && method !== "HEAD") headers["X-CSRF-Token"] = csrf;
  return { headers, credentials: "include" };
}

function parseTimeMs(raw: unknown, fallbackMs: number): number {
  if (typeof raw === "string") {
    const parsed = Date.parse(raw);
    if (Number.isFinite(parsed)) return parsed;
  }
  return Date.now() + fallbackMs;
}

function relayError(status: number, text: string): HarnessError {
  let payload: unknown = null;
  try {
    payload = text ? JSON.parse(text) : null;
  } catch {
    payload = null;
  }
  return errorFromPayload(status, `HTTP ${status}`, text);
}

async function endRemoteRelaySession(ticket: RelayTicket): Promise<void> {
  try {
    const base = await relayApiBase(ticket.binding);
    const auth = await relayAuth("DELETE", base);
    await fetch(`${base}/v1/relay/sessions/${encodeURIComponent(ticket.id)}`, {
      method: "DELETE",
      headers: auth.headers,
      credentials: auth.credentials,
      redirect: "error",
      keepalive: true,
    });
  } catch {
    // Best-effort release; Server expiry also ends the session.
  }
}

function releaseRelayTicket(notifyServer: boolean): void {
  const ticket = activeRelayTicket;
  activeRelayTicket = null;
  relayTicketInFlight = null;
  if (!ticket) return;
  if (ticket.timer !== null) clearTimeout(ticket.timer);
  if (notifyServer) void endRemoteRelaySession(ticket);
}

function scheduleRelayRenewal(ticket: RelayTicket): void {
  if (ticket.timer !== null) clearTimeout(ticket.timer);
  const delay = Math.max(1000, ticket.renewAtMs - Date.now() + 1000);
  const handle = setTimeout(() => {
    void renewRelayTicket(ticket);
  }, delay);
  (handle as unknown as { unref?: () => void }).unref?.();
  ticket.timer = handle;
}

async function renewRelayTicket(ticket: RelayTicket): Promise<void> {
  if (activeRelayTicket !== ticket) return;
  const base = await relayApiBase(ticket.binding);
  const auth = await relayAuth("POST", base);
  const headers = {
    ...auth.headers,
    "content-type": "application/json",
  };
  let response: Response;
  try {
    response = await fetch(
      `${base}/v1/relay/sessions/${encodeURIComponent(ticket.id)}/renew`,
      {
        method: "POST",
        headers,
        body: "{}",
        credentials: auth.credentials,
        redirect: "error",
      },
    );
  } catch {
    if (activeRelayTicket === ticket) {
      const retry = setTimeout(() => void renewRelayTicket(ticket), 5000);
      (retry as unknown as { unref?: () => void }).unref?.();
      ticket.timer = retry;
    }
    return;
  }
  if (activeRelayTicket !== ticket) return;
  const text = await response.text();
  if (!response.ok) {
    if (response.status === 401 || response.status === 403 || response.status === 409) {
      releaseRelayTicket(false);
    } else if (Date.now() < ticket.expiresAtMs) {
      const retry = setTimeout(() => void renewRelayTicket(ticket), 5000);
      (retry as unknown as { unref?: () => void }).unref?.();
      ticket.timer = retry;
    } else {
      releaseRelayTicket(false);
    }
    return;
  }
  try {
    const payload = JSON.parse(text) as {
      access_token?: string;
      expires_at?: string;
      renew_after?: string;
    };
    if (typeof payload.access_token !== "string" || !payload.access_token) {
      releaseRelayTicket(false);
      return;
    }
    ticket.token = payload.access_token;
    ticket.renewAtMs = parseTimeMs(payload.renew_after, 4 * 60 * 1000);
    ticket.expiresAtMs = parseTimeMs(payload.expires_at, 5 * 60 * 1000);
    scheduleRelayRenewal(ticket);
  } catch {
    releaseRelayTicket(false);
  }
}

async function createRelayTicket(binding: RelayAccessBinding): Promise<RelayTicket> {
  const base = await relayApiBase(binding);
  const key = relayBindingKey(binding, base);
  const auth = await relayAuth("POST", base);
  const headers = { ...auth.headers, "content-type": "application/json" };
  let response: Response;
  try {
    response = await fetch(`${base}/v1/relay/sessions`, {
      method: "POST",
      headers,
      body: JSON.stringify({ harness_id: binding.harnessId, key_id: binding.keyId }),
      credentials: auth.credentials,
      redirect: "error",
    });
  } catch (failure) {
    const detail = failure instanceof Error ? failure.message : String(failure);
    throw new HarnessError(`无法获取中继访问票据：${detail}`, {
      code: "network_error",
      network: true,
    });
  }
  const text = await response.text();
  if (!response.ok) {
    throw relayError(response.status, text);
  }
  let payload: {
    id?: string;
    access_token?: string;
    renew_after?: string;
    expires_at?: string;
  };
  try {
    payload = JSON.parse(text) as typeof payload;
  } catch {
    throw new HarnessError("中继票据响应无效", { code: "invalid_response" });
  }
  if (typeof payload.id !== "string" || typeof payload.access_token !== "string") {
    throw new HarnessError("中继票据响应缺少字段", { code: "invalid_response" });
  }
  const ticket: RelayTicket = {
    key,
    binding,
    id: payload.id,
    token: payload.access_token,
    renewAtMs: parseTimeMs(payload.renew_after, 4 * 60 * 1000),
    expiresAtMs: parseTimeMs(payload.expires_at, 5 * 60 * 1000),
    timer: null,
  };
  if (activeRelayTicket && activeRelayTicket.key !== key) {
    releaseRelayTicket(true);
  }
  activeRelayTicket = ticket;
  scheduleRelayRenewal(ticket);
  return ticket;
}

/** Obtain or reuse the current short-lived Server relay access ticket. */
export async function ensureRelayAccess(binding: RelayAccessBinding): Promise<string> {
  if (!binding.harnessId || !binding.keyId) {
    throw new HarnessError("中继连接缺少设备或密钥标识", {
      code: "relay_binding_required",
    });
  }
  const base = await relayApiBase(binding);
  const key = relayBindingKey(binding, base);
  if (activeRelayTicket && activeRelayTicket.key === key) {
    return activeRelayTicket.token;
  }
  if (relayTicketInFlight && relayTicketInFlight.key === key) {
    return (await relayTicketInFlight.promise).token;
  }
  if (activeRelayTicket && activeRelayTicket.key !== key) {
    releaseRelayTicket(true);
  }
  const promise = createRelayTicket(binding);
  relayTicketInFlight = { key, promise };
  try {
    const ticket = await promise;
    return ticket.token;
  } finally {
    if (relayTicketInFlight?.promise === promise) relayTicketInFlight = null;
  }
}

export function clearRelayAccess(notifyServer = true): void {
  releaseRelayTicket(notifyServer);
}

addGenerationListener(() => {
  const connection = getConnection();
  if (!connection || connection.source !== "relay") {
    releaseRelayTicket(true);
  }
});

export interface HarnessErrorOptions {
  status?: number | null;
  code?: string;
  network?: boolean;
  stale?: boolean;
  aborted?: boolean;
}

export class HarnessError extends Error {
  status: number | null;
  code: string;
  network: boolean;
  stale: boolean;
  aborted: boolean;

  constructor(message: string, options: HarnessErrorOptions = {}) {
    super(message);
    this.name = "HarnessError";
    this.status = options.status ?? null;
    this.code = options.code ?? "error";
    this.network = options.network ?? false;
    this.stale = options.stale ?? false;
    this.aborted = options.aborted ?? false;
  }
}

export function isAuthError(error: unknown): boolean {
  return (
    error instanceof HarnessError &&
    (error.status === 401 || error.status === 403)
  );
}

export function isNetworkError(error: unknown): boolean {
  return error instanceof HarnessError && error.network;
}

export function isStaleConnectionError(error: unknown): boolean {
  return error instanceof HarnessError && error.stale;
}

const activeControllers = new Set<{
  generation: number;
  controller: AbortController;
}>();

addGenerationListener((change) => {
  for (const entry of Array.from(activeControllers)) {
    if (entry.generation !== change.generation) {
      entry.controller.abort();
      activeControllers.delete(entry);
    }
  }
});

function normalizedNodePath(path: string): string {
  if (/^[a-z][a-z0-9+.-]*:/i.test(path) || path.startsWith("//")) {
    throw new HarnessError("节点请求只接受受控的相对 API 路径", {
      code: "invalid_node_url",
    });
  }
  return path.startsWith("/") ? path : `/${path}`;
}

function targetUrl(
  path: string,
  connection: NodeConnection | null,
  relayOrigin?: string | null,
): string {
  const normalized = normalizedNodePath(path);
  if (relayOrigin && connection) {
    const query = new URLSearchParams({
      origin: connection.origin,
      path: normalized,
    });
    return `${relayOrigin}/lan-proxy?${query.toString()}`;
  }
  return connection ? `${connection.origin}${normalized}` : normalized;
}

function errorFromPayload(
  status: number,
  statusText: string,
  text: string,
): HarnessError {
  let payload: unknown = null;
  if (text) {
    try {
      payload = JSON.parse(text);
    } catch {
      payload = null;
    }
  }
  if (payload && typeof payload === "object") {
    const record = payload as Record<string, unknown>;
    if (typeof record.message === "string" && record.message) {
      const code =
        typeof record.code === "string" && record.code
          ? record.code
          : `http_${status}`;
      return new HarnessError(record.message, { status, code });
    }
    // Migration compatibility: legacy handlers return `{error: "..."}`.
    if (typeof record.error === "string" && record.error) {
      const raw = record.error;
      const colon = raw.indexOf(":");
      const code = colon > 0 ? raw.slice(0, colon).trim() : `http_${status}`;
      return new HarnessError(raw, { status, code: code || "error" });
    }
  }
  return new HarnessError(
    text.trim() || statusText || `HTTP ${status}`,
    { status, code: `http_${status}` },
  );
}

export interface NodeFetchOptions {
  method?: string;
  body?: string | BodyInit | null;
  headers?: Record<string, string>;
  signal?: AbortSignal;
  /** Override the Bearer token for local management requests. */
  tokenOverride?: string | null;
  /** For raw streaming responses (SSE): do not auto-parse errors here. */
  stream?: boolean;
  accept?: string;
}

/**
 * Low-level node fetch with auth, redirect rejection, credentials omission and
 * generation cancellation. Returns an OK Response; non-OK throws HarnessError.
 */
export async function nodeFetch(
  path: string,
  options: NodeFetchOptions = {},
): Promise<Response> {
  const connection = getConnection();
  const generation = getConnectionGeneration();
  let relayOrigin: string | null = null;
  if (desktop.isTauri && connection?.trustedCa) {
    relayOrigin = await desktop.lanRelayOrigin();
    if (getConnectionGeneration() !== generation) {
      throw new HarnessError("连接已切换，旧请求已取消", {
        code: "stale_connection",
        stale: true,
        aborted: true,
      });
    }
  }
  const url = targetUrl(path, connection, relayOrigin);
  const headers: Record<string, string> = {
    Accept: options.accept ?? "application/json",
    ...(options.headers ?? {}),
  };
  if (options.body !== undefined && options.body !== null) {
    if (!Object.keys(headers).some((key) => key.toLowerCase() === "content-type")) {
      headers["content-type"] = "application/json";
    }
  }
  const token =
    options.tokenOverride !== undefined
      ? options.tokenOverride
      : connection?.token ?? null;
  if (token) {
    headers.Authorization = `Bearer ${token}`;
  }
  if (
    connection?.source === "relay" &&
    options.tokenOverride === undefined &&
    !normalizedNodePath(path).startsWith("/api/node")
  ) {
    const relayToken = await ensureRelayAccess({
      origin: connection.origin,
      harnessId: connection.harnessId ?? connection.id,
      keyId: connection.keyId ?? "",
      relayApiBase: connection.relayApiBase,
    });
    if (getConnectionGeneration() !== generation) {
      throw new HarnessError("连接已切换，旧请求已取消", {
        code: "stale_connection",
        stale: true,
        aborted: true,
      });
    }
    headers["X-Xgrass-Relay-Access"] = relayToken;
  }

  const controller = new AbortController();
  const entry = { generation, controller };
  activeControllers.add(entry);
  let detachSignal: (() => void) | null = null;
  const abortInternal = () => {
    controller.abort();
    activeControllers.delete(entry);
  };
  if (options.signal) {
    if (options.signal.aborted) controller.abort();
    else {
      options.signal.addEventListener("abort", abortInternal, { once: true });
      detachSignal = () => options.signal!.removeEventListener("abort", abortInternal);
    }
  }

  let response: Response;
  try {
    response = await fetch(url, {
      method: options.method ?? "GET",
      headers,
      body: options.body ?? undefined,
      credentials: "omit",
      redirect: "error",
      signal: controller.signal,
    });
  } catch (failure) {
    activeControllers.delete(entry);
    detachSignal?.();
    if (getConnectionGeneration() !== generation) {
      throw new HarnessError("连接已切换，旧请求已取消", {
        code: "stale_connection",
        stale: true,
        aborted: true,
      });
    }
    if (options.signal?.aborted) {
      throw new HarnessError("请求已取消", {
        code: "aborted",
        aborted: true,
      });
    }
    const detail = failure instanceof Error ? failure.message : String(failure);
    throw new HarnessError(`无法连接到节点：${detail}`, {
      code: "network_error",
      network: true,
    });
  }
  if (!options.stream) {
    detachSignal?.();
    activeControllers.delete(entry);
  }

  if (getConnectionGeneration() !== generation) {
    throw new HarnessError("连接已切换，旧响应已丢弃", {
      code: "stale_connection",
      stale: true,
      aborted: true,
    });
  }

  if (!response.ok) {
    if (connection?.source === "relay" && (response.status === 401 || response.status === 403)) {
      clearRelayAccess(false);
    }
    if (options.stream) {
      return response;
    }
    let text = "";
    try {
      text = await response.text();
    } catch {
      // ignore body read failure
    }
    throw errorFromPayload(response.status, response.statusText, text);
  }
  return response;
}

function invalidNodeResponse(message: string): HarnessError {
  return new HarnessError(message, {
    status: 200,
    code: "invalid_response",
  });
}

function emptyNodeResponse(message: string): HarnessError {
  return new HarnessError(message, {
    status: 200,
    code: "empty_response",
  });
}

function isPlainObject(value: unknown): value is Record<string, unknown> {
  return Boolean(value) && typeof value === "object" && !Array.isArray(value);
}

function requireJsonObject(
  raw: unknown,
  emptyMessage: string,
  invalidMessage: string,
): Record<string, unknown> {
  if (raw == null) throw emptyNodeResponse(emptyMessage);
  if (!isPlainObject(raw)) throw invalidNodeResponse(invalidMessage);
  return raw;
}

/** Validate the chat `/api/meta` response against the Node meta contract. */
export function validateChatMetaPayload(raw: unknown): Meta {
  const payload = requireJsonObject(
    raw,
    "聊天 meta 响应为空",
    "聊天 meta 响应无效：需要 JSON 对象",
  );
  for (const field of ["provider", "model", "workdir", "thinking", "permission"]) {
    if (typeof payload[field] !== "string") {
      throw invalidNodeResponse(`聊天 meta 响应缺少 ${field}`);
    }
  }
  if (typeof payload.schedules !== "number" || !Number.isFinite(payload.schedules)) {
    throw invalidNodeResponse("聊天 meta 响应的 schedules 无效");
  }
  if (payload.harness_id !== undefined && typeof payload.harness_id !== "string") {
    throw invalidNodeResponse("聊天 meta 响应的 harness_id 无效");
  }
  if (
    payload.protocol_version !== undefined &&
    (typeof payload.protocol_version !== "number" ||
      !Number.isFinite(payload.protocol_version))
  ) {
    throw invalidNodeResponse("聊天 meta 响应的 protocol_version 无效");
  }
  if (
    payload.capabilities !== undefined &&
    (!isPlainObject(payload.capabilities) ||
      Object.values(payload.capabilities).some((value) => typeof value !== "boolean"))
  ) {
    throw invalidNodeResponse("聊天 meta 响应的 capabilities 无效");
  }
  return payload as unknown as Meta;
}

/** Validate a chat `/api/history` payload while keeping legal empty lists. */
export function validateHistoryPayload(
  raw: unknown,
  options: { requireSchedules: boolean },
): HistoryPayload {
  const payload = requireJsonObject(
    raw,
    "对话历史响应为空",
    "对话历史响应无效",
  );
  if (!Array.isArray(payload.messages)) {
    throw invalidNodeResponse("对话历史响应缺少 messages 列表");
  }
  if (options.requireSchedules && !Array.isArray(payload.schedules)) {
    throw invalidNodeResponse("对话历史响应缺少 schedules 列表");
  }
  if (payload.hasMore !== undefined && typeof payload.hasMore !== "boolean") {
    throw invalidNodeResponse("对话历史响应的 hasMore 无效");
  }
  if (
    payload.beforeSeq !== undefined &&
    payload.beforeSeq !== null &&
    typeof payload.beforeSeq !== "number"
  ) {
    throw invalidNodeResponse("对话历史响应的 beforeSeq 无效");
  }
  return payload as unknown as HistoryPayload;
}

/** Validate a chat `/api/apps` payload while keeping legal empty lists. */
export function validateAppListPayload(raw: unknown): AppListPayload {
  const payload = requireJsonObject(
    raw,
    "应用列表响应为空",
    "应用列表响应无效",
  );
  if (!Array.isArray(payload.apps)) {
    throw invalidNodeResponse("应用列表响应缺少 apps 列表");
  }
  if (payload.diagnostics !== undefined && !Array.isArray(payload.diagnostics)) {
    throw invalidNodeResponse("应用列表响应的 diagnostics 无效");
  }
  return normalizeAppListPayload(payload);
}

interface ReadDiagInfo {
  readResult: DiagReadResult;
  bytes: number | null;
  jsonTop: DiagJsonTopType | null;
  endReason: string;
}

export async function readJsonResponse<T>(
  response: Response,
  signal?: AbortSignal,
  onRead?: (info: ReadDiagInfo) => void,
): Promise<T> {
  let text: string;
  try {
    text = await response.text();
  } catch (failure) {
    if (signal?.aborted) {
      onRead?.({
        readResult: "error",
        bytes: null,
        jsonTop: null,
        endReason: "aborted",
      });
      throw new HarnessError("请求已取消", { code: "aborted", aborted: true });
    }
    const detail = failure instanceof Error ? failure.message : String(failure);
    onRead?.({
      readResult: "error",
      bytes: null,
      jsonTop: null,
      endReason: "read_error",
    });
    throw new HarnessError(`读取节点响应失败：${detail}`, {
      status: response.status,
      code: "response_read_failed",
      network: true,
    });
  }
  const bytes = utf8ByteLength(text);
  const jsonTop = jsonTopType(text);
  if (!text.trim()) {
    onRead?.({ readResult: "ok", bytes, jsonTop, endReason: "empty" });
    return null as T;
  }
  try {
    const value = JSON.parse(text) as T;
    onRead?.({ readResult: "ok", bytes, jsonTop, endReason: "ok" });
    return value;
  } catch {
    onRead?.({ readResult: "ok", bytes, jsonTop, endReason: "invalid_json" });
    throw new HarnessError("节点返回了无效 JSON", {
      status: response.status,
      code: "invalid_json",
    });
  }
}

export interface JsonRequestOptions {
  method?: string;
  body?: unknown;
  headers?: Record<string, string>;
  signal?: AbortSignal;
  tokenOverride?: string | null;
}

function chatApiCategory(path: string): string {
  const clean = path.split("?")[0];
  if (clean === "/api/meta") return "chat_meta";
  if (clean === "/api/history") return "chat_history";
  if (clean === "/api/tasks") return "chat_tasks";
  if (clean === "/api/apps") return "chat_apps";
  return "node_other";
}

export async function requestJson<T>(
  path: string,
  options: JsonRequestOptions = {},
): Promise<T> {
  const started = Date.now();
  let status: number | null = null;
  const readDiag: {
    result: DiagReadResult;
    bytes: number | null;
    jsonTop: DiagJsonTopType | null;
    endReason: string;
  } = {
    result: "skipped",
    bytes: null,
    jsonTop: null,
    endReason: "network_error",
  };
  try {
    const body =
      options.body === undefined
        ? undefined
        : typeof options.body === "string"
          ? options.body
          : JSON.stringify(options.body);
    const response = await nodeFetch(path, {
      method: options.method ?? (body !== undefined ? "POST" : "GET"),
      body,
      headers: options.headers,
      signal: options.signal,
      tokenOverride: options.tokenOverride,
    });
    status = response.status;
    const value = await readJsonResponse<T>(response, options.signal, (info) => {
      readDiag.result = info.readResult;
      readDiag.bytes = info.bytes;
      readDiag.jsonTop = info.jsonTop;
      readDiag.endReason = info.endReason;
    });
    return value;
  } catch (failure) {
    if (failure instanceof HarnessError) {
      if (failure.aborted) readDiag.endReason = "aborted";
      else if (readDiag.result === "error") readDiag.endReason = "read_error";
      else if (failure.code === "invalid_json") readDiag.endReason = "invalid_json";
      else if (failure.code === "empty_response") readDiag.endReason = "empty_response";
      else if (failure.code === "invalid_response") readDiag.endReason = "invalid_response";
      else if (failure.code === "stale_connection") readDiag.endReason = "stale";
      else if (failure.network) readDiag.endReason = "network_error";
      else if (failure.status !== null && failure.status >= 400) {
        readDiag.endReason = "http_error";
      }
    }
    throw failure;
  } finally {
    diagRequest("chat", {
      api: chatApiCategory(path),
      status,
      durationMs: Math.max(0, Date.now() - started),
      readResult: readDiag.result,
      bytes: readDiag.bytes,
      jsonTop: readDiag.jsonTop,
      endReason: readDiag.endReason,
    });
  }
}

export interface AttachmentFetchResult {
  bytes: ArrayBuffer;
  contentType: string;
  contentDisposition: string | null;
}

/** Windows hosts store `\` paths; relay query validation and Host both accept `/`. */
export function encodeAttachmentQuery(path: string): string {
  return encodeURIComponent(path.replace(/\\/g, "/"));
}

export async function fetchAttachment(
  path: string,
  signal?: AbortSignal,
): Promise<AttachmentFetchResult> {
  const response = await nodeFetch(
    `/api/attachment?path=${encodeAttachmentQuery(path)}`,
    { accept: "*/*", signal },
  );
  const contentType = response.headers.get("content-type") ?? "application/octet-stream";
  return {
    bytes: await response.arrayBuffer(),
    contentType,
    contentDisposition: response.headers.get("content-disposition"),
  };
}

// --------------------------------------------------------------------- SSE

export interface SseFrame {
  event: string;
  data: string;
  id: string;
}

/**
 * Incremental SSE parser: handles CRLF/LF/CR split across chunks, multi-line
 * data, comments/heartbeats and UTF-8 bytes split (bytes are decoded with a
 * streaming TextDecoder before reaching this parser).
 */
export class SseParser {
  private buffer = "";
  private eventName = "";
  private dataLines: string[] = [];
  private lastId = "";

  push(text: string): SseFrame[] {
    this.buffer += text;
    return this.drain(false);
  }

  finish(): SseFrame[] {
    const frames = this.drain(true);
    if (this.buffer.length > 0) {
      const line = this.buffer;
      this.buffer = "";
      this.handleLine(line, frames);
    }
    this.dispatch(frames);
    return frames;
  }

  private drain(final: boolean): SseFrame[] {
    const frames: SseFrame[] = [];
    let index = 0;
    while (index < this.buffer.length) {
      const ch = this.buffer[index];
      if (ch === "\n") {
        const line = this.buffer.slice(0, index);
        this.buffer = this.buffer.slice(index + 1);
        this.handleLine(line, frames);
        index = 0;
        continue;
      }
      if (ch === "\r") {
        if (index + 1 < this.buffer.length) {
          const skip = this.buffer[index + 1] === "\n" ? 2 : 1;
          const line = this.buffer.slice(0, index);
          this.buffer = this.buffer.slice(index + skip);
          this.handleLine(line, frames);
          index = 0;
          continue;
        }
        if (final) {
          const line = this.buffer.slice(0, index);
          this.buffer = "";
          this.handleLine(line, frames);
          break;
        }
        // Trailing CR: wait for a possible LF in the next chunk.
        break;
      }
      index += 1;
    }
    return frames;
  }

  private handleLine(line: string, frames: SseFrame[]): void {
    if (line === "") {
      this.dispatch(frames);
      return;
    }
    if (line.startsWith(":")) {
      // Comment / heartbeat.
      return;
    }
    const colon = line.indexOf(":");
    let field: string;
    let value: string;
    if (colon === -1) {
      field = line;
      value = "";
    } else {
      field = line.slice(0, colon);
      value = line.slice(colon + 1);
      if (value.startsWith(" ")) value = value.slice(1);
    }
    switch (field) {
      case "data":
        this.dataLines.push(value);
        break;
      case "event":
        this.eventName = value;
        break;
      case "id":
        if (!value.includes("\u0000")) this.lastId = value;
        break;
      default:
        // `retry` and unknown fields are ignored; no implicit replay assumptions.
        break;
    }
  }

  private dispatch(frames: SseFrame[]): void {
    if (this.dataLines.length > 0) {
      frames.push({
        event: this.eventName || "message",
        data: this.dataLines.join("\n"),
        id: this.lastId,
      });
    }
    this.eventName = "";
    this.dataLines = [];
  }
}

export function parseSseChatEvent(frame: SseFrame): ChatEvent | null {
  if (frame.event !== "message" && frame.event !== "" && frame.event !== "chat-event") {
    return null;
  }
  if (!frame.data) return null;
  try {
    return JSON.parse(frame.data) as ChatEvent;
  } catch {
    return null;
  }
}

/** Feed one decoded response body into an SSE parser and emit frames. */
export async function consumeSseBody(
  body: ReadableStream<Uint8Array>,
  onFrame: (frame: SseFrame) => void,
  signal?: AbortSignal,
): Promise<void> {
  const reader = body.getReader();
  const decoder = new TextDecoder("utf-8");
  const parser = new SseParser();
  try {
    while (true) {
      if (signal?.aborted) break;
      const { value, done } = await reader.read();
      if (done) break;
      if (value) {
        const text = decoder.decode(value, { stream: true });
        for (const frame of parser.push(text)) onFrame(frame);
      }
    }
    const tail = decoder.decode();
    if (tail) {
      for (const frame of parser.push(tail)) onFrame(frame);
    }
    for (const frame of parser.finish()) onFrame(frame);
  } finally {
    try {
      reader.releaseLock();
    } catch {
      // ignore
    }
  }
}

export type SseStatus = "open" | "reconnecting" | "unauthorized" | "forbidden";

export interface SseHandlers {
  onEvent: (event: ChatEvent) => void;
  onStatus?: (status: SseStatus) => void;
  /** Called after a reconnect succeeds (not on the first open). May be async:
   * the new connection's body is consumed only after it settles, so history
   * refresh lands before the connection's first `live-snapshot` frame. The
   * optional signal aborts when the bounded wait expires or the stream stops. */
  onReconnected?: (signal?: AbortSignal) => void | Promise<void>;
}

export interface SubscribeSseOptions {
  backoffMs?: number[];
  /** Upper bound for awaiting `onReconnected` before reading the stream. */
  reconnectRefreshTimeoutMs?: number;
}

export const DEFAULT_SSE_BACKOFF_MS = [500, 1000, 2000, 4000, 8000, 10000];
export const DEFAULT_RECONNECT_REFRESH_TIMEOUT_MS = 5000;

/**
 * Subscribe to `/api/events` with fetch + Header auth. Reconnects with capped
 * exponential backoff; 401/403 stop retrying and surface a non-network status.
 */
export function subscribeHarnessEvents(
  handlers: SseHandlers,
  options: SubscribeSseOptions = {},
): () => void {
  const backoff = options.backoffMs ?? DEFAULT_SSE_BACKOFF_MS;
  const reconnectRefreshTimeoutMs =
    options.reconnectRefreshTimeoutMs ?? DEFAULT_RECONNECT_REFRESH_TIMEOUT_MS;
  const generation = getConnectionGeneration();
  let closed = false;
  let everOpened = false;
  let attempt = 0;
  let currentController: AbortController | null = null;
  let reconnectTimer: ReturnType<typeof setTimeout> | null = null;
  let refreshController: AbortController | null = null;
  let refreshTimer: ReturnType<typeof setTimeout> | null = null;

  const stop = () => {
    if (closed) return;
    closed = true;
    if (reconnectTimer !== null) {
      clearTimeout(reconnectTimer);
      reconnectTimer = null;
    }
    if (refreshTimer !== null) {
      clearTimeout(refreshTimer);
      refreshTimer = null;
    }
    refreshController?.abort();
    refreshController = null;
    currentController?.abort();
    currentController = null;
    unregisterGeneration();
  };

  const awaitReconnectRefresh = async (): Promise<void> => {
    const handler = handlers.onReconnected;
    if (!handler) return;
    const controller = new AbortController();
    refreshController = controller;
    try {
      await new Promise<void>((resolve) => {
        let settled = false;
        const onAbort = () => finish();
        const finish = () => {
          if (settled) return;
          settled = true;
          controller.signal.removeEventListener("abort", onAbort);
          if (refreshTimer !== null) {
            clearTimeout(refreshTimer);
            refreshTimer = null;
          }
          if (refreshController === controller) refreshController = null;
          resolve();
        };
        controller.signal.addEventListener("abort", onAbort, { once: true });
        const timeoutMs = Math.max(0, reconnectRefreshTimeoutMs);
        if (timeoutMs > 0) {
          refreshTimer = setTimeout(() => {
            refreshTimer = null;
            controller.abort();
            finish();
          }, timeoutMs);
          (refreshTimer as unknown as { unref?: () => void }).unref?.();
        }
        Promise.resolve()
          .then(() => handler(controller.signal))
          .then(finish, finish);
      });
    } finally {
      if (refreshTimer !== null) {
        clearTimeout(refreshTimer);
        refreshTimer = null;
      }
      if (refreshController === controller) refreshController = null;
    }
  };

  const unregisterGeneration = addGenerationListener((change) => {
    if (change.generation !== generation) stop();
  });

  const scheduleReconnect = () => {
    if (closed) return;
    const delay = backoff[Math.min(attempt, backoff.length - 1)] ?? 10000;
    attempt += 1;
    reconnectTimer = setTimeout(() => {
      reconnectTimer = null;
      void connect();
    }, delay);
  };

  const handleFatalStatus = (status: number): boolean => {
    if (status === 401) {
      handlers.onStatus?.("unauthorized");
      stop();
      return true;
    }
    if (status === 403) {
      handlers.onStatus?.("forbidden");
      stop();
      return true;
    }
    return false;
  };

  const connect = async () => {
    if (closed) return;
    const controller = new AbortController();
    currentController = controller;
    try {
      const response = await nodeFetch("/api/events", {
        method: "GET",
        headers: {
          Accept: "text/event-stream",
        },
        signal: controller.signal,
        stream: true,
        accept: "text/event-stream",
      });
      if (handleFatalStatus(response.status)) return;
      if (!response.ok) {
        let text = "";
        try {
          text = await response.text();
        } catch {
          // ignore
        }
        throw errorFromPayload(response.status, response.statusText, text);
      }
      if (!response.body) {
        throw new HarnessError("事件流没有响应体", { code: "empty_stream" });
      }
      attempt = 0;
      if (everOpened) {
        await awaitReconnectRefresh();
        if (closed || controller.signal.aborted) return;
        if (getConnectionGeneration() !== generation) {
          stop();
          return;
        }
      }
      everOpened = true;
      handlers.onStatus?.("open");
      await consumeSseBody(
        response.body,
        (frame) => {
          if (closed) return;
          const parsed = parseSseChatEvent(frame);
          if (parsed) handlers.onEvent(parsed);
        },
        controller.signal,
      );
      if (closed || controller.signal.aborted) return;
      if (getConnectionGeneration() !== generation) {
        stop();
        return;
      }
      handlers.onStatus?.("reconnecting");
      scheduleReconnect();
    } catch (failure) {
      if (closed || controller.signal.aborted) return;
      if (failure instanceof HarnessError) {
        if (failure.stale) {
          stop();
          return;
        }
        if (failure.status !== null && handleFatalStatus(failure.status)) return;
      }
      if (getConnectionGeneration() !== generation) {
        stop();
        return;
      }
      handlers.onStatus?.("reconnecting");
      scheduleReconnect();
    } finally {
      if (currentController === controller) currentController = null;
    }
  };

  void connect();
  return stop;
}

/** Exposed for tests: whether a node connection is currently configured. */
export function harnessConfigured(): boolean {
  return isNodeConfigured();
}
