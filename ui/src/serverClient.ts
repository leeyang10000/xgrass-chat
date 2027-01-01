/**
 * Server control-plane client (`/v1/*`).
 *
 * Web uses host-only HttpOnly session cookies plus the X-CSRF-Token header for
 * writes. Tauri uses a revocable Bearer session (stored in the OS secure store
 * by the UI layer) and never sends ambient cookies. Account cookies/PATs are
 * never attached to Harness node requests.
 */
import {
  diagRequest,
  jsonTopType,
  utf8ByteLength,
  type DiagJsonTopType,
  type DiagReadResult,
} from "./sessionDiagnostics.ts";

/** Server origin for packaged desktop (Tauri release) builds. */
export const RELEASE_SERVER_URL =
  (
    import.meta as unknown as { env?: { VITE_XGRASS_SERVER_URL?: string } }
  ).env?.VITE_XGRASS_SERVER_URL?.trim() || "https://chat-server.example.com";
/** Local debugging default for Tauri dev (matches xgrass-server's default port). */
export const DEV_DEFAULT_SERVER_URL = "http://127.0.0.1:3100";

/** Normalize a Server address to its http(s) origin; rejects paths/credentials. */
export function normalizeServerUrl(raw: string | undefined): string {
  const trimmed = (raw ?? "").trim().replace(/\/+$/, "");
  if (!trimmed) {
    throw new ServerClientError("Server 地址无效", { code: "invalid_server_url" });
  }
  let parsed: URL;
  try {
    parsed = new URL(trimmed);
  } catch {
    throw new ServerClientError("Server 地址无效", { code: "invalid_server_url" });
  }
  if (parsed.protocol !== "http:" && parsed.protocol !== "https:") {
    throw new ServerClientError("Server 地址只支持 http 或 https", {
      code: "invalid_server_url",
    });
  }
  if (parsed.username || parsed.password) {
    throw new ServerClientError("Server 地址不能包含用户名或密码", {
      code: "invalid_server_url",
    });
  }
  if (parsed.search || parsed.hash) {
    throw new ServerClientError("Server 地址不能包含查询参数或片段", {
      code: "invalid_server_url",
    });
  }
  if (parsed.pathname && parsed.pathname !== "/") {
    throw new ServerClientError("Server 地址只填写协议、主机和端口", {
      code: "invalid_server_url",
    });
  }
  return parsed.origin;
}

export interface ServerUrlPolicy {
  /** Desktop (Tauri) or Web (relative same-origin cookies). */
  isDesktop: boolean;
  /** Packaged release build: fixed origin, stored dev preference ignored. */
  isRelease: boolean;
  storedPref?: string | null;
  releaseUrl?: string;
  devDefaultUrl?: string;
}

/**
 * Single source of truth for the effective Server base URL.
 * Web uses the same origin (`""`); desktop release is fixed; desktop dev reads
 * the normalized `server_url` preference and falls back to the local default.
 */
export function resolveServerUrl(policy: ServerUrlPolicy): string {
  if (!policy.isDesktop) return "";
  if (policy.isRelease) return policy.releaseUrl ?? RELEASE_SERVER_URL;
  const fallback = policy.devDefaultUrl ?? DEV_DEFAULT_SERVER_URL;
  const raw = (policy.storedPref ?? "").trim();
  if (!raw) return fallback;
  try {
    return normalizeServerUrl(raw);
  } catch {
    return fallback;
  }
}

export type ServerFailureKind =
  | "unauthorized"
  | "network"
  | "validation"
  | "other";

/** Split Server failures so callers never treat network errors as 401/logout. */
export function classifyServerFailure(error: unknown): ServerFailureKind {
  if (error instanceof ServerClientError) {
    // Transport/read failures must never be misreported as an expired account,
    // even when they happened while reading a 401 response.
    if (error.network || error.code === "network_error") return "network";
    if (error.status === 401) return "unauthorized";
    if (error.status === null || error.status === 400 || error.status === 422) {
      return "validation";
    }
    return "other";
  }
  return "other";
}

export interface ServerUser {
  id: string;
  email: string;
  created_at: string;
  role?: string;
}

export interface ServerSessionInfo {
  id: string;
  kind: string;
  scopes: string[];
  created_at: string;
  expires_at: string;
}

export interface ServerMeResponse {
  user: ServerUser;
  session: ServerSessionInfo;
}

export interface ServerAuthResponse {
  user: ServerUser;
  session_id?: string;
  expires_at?: string;
  csrf_token?: string;
  token?: string;
  token_kind?: string;
  client_id?: string;
  client_credential?: string;
}

export type RelayStatus =
  | "disabled"
  | "connecting"
  | "offline"
  | "ready"
  | "revoked"
  | "unsupported";

export interface ClaimedKey {
  id: string;
  name: string;
  harness_id: string;
  token: string;
  /** Legacy: always null; never used as a remote candidate. */
  frp_endpoint?: string | null;
  last_seen: string | null;
  local: boolean;
  /** Optional new fields; absent on older Servers. */
  harness_name?: string | null;
  /** When the device first joined this account; absent on older Servers. */
  added_at?: string | null;
  /** Legacy status: omitted or disabled; never used for relay. */
  frp_status?: RelayStatus | string | null;
  relay_status?: RelayStatus | string | null;
  relay_endpoint?: string | null;
  /** Optimistic epoch for owner revoke/re-approve. */
  relay_policy_epoch?: number;
}

export interface RelaySession {
  id: string;
  harness_id: string;
  key_id: string;
  client_id: string;
  endpoint: string;
  origin: string;
  access_token: string;
  expires_at: string;
  renew_after: string;
  generation: number;
}

export interface RelaySessionRenewal {
  id: string;
  access_token: string;
  expires_at: string;
  renew_after: string;
}

export interface RelayPolicyView {
  protocol?: string | null;
  status: RelayStatus | string;
  public_origin?: string | null;
  policy_epoch: number;
  reason_code?: string | null;
}

export interface ClaimResponse {
  key: ClaimedKey;
}

export interface KeysResponse {
  keys: ClaimedKey[];
}

export interface TokenMeta {
  id: string;
  name: string | null;
  scopes: string[];
  created_at: string;
  expires_at: string;
  revoked_at?: string | null;
  last_used_at?: string | null;
}

export interface TokenListResponse {
  tokens: TokenMeta[];
}

export interface CreateTokenResponse {
  token: string;
  token_once: boolean;
  token_meta: TokenMeta;
}

export class ServerClientError extends Error {
  status: number | null;
  code: string;
  network: boolean;

  constructor(
    message: string,
    options: { status?: number | null; code?: string; network?: boolean } = {},
  ) {
    super(message);
    this.name = "ServerClientError";
    this.status = options.status ?? null;
    this.code = options.code ?? "error";
    this.network = options.network ?? false;
  }
}

function normalizeBaseUrl(raw: string | undefined): string {
  const trimmed = (raw ?? "").trim().replace(/\/+$/, "");
  if (!trimmed) return "";
  let parsed: URL;
  try {
    parsed = new URL(trimmed);
  } catch {
    throw new ServerClientError("Server 地址无效", { code: "invalid_server_url" });
  }
  if (parsed.protocol !== "http:" && parsed.protocol !== "https:") {
    throw new ServerClientError("Server 地址只支持 http 或 https", {
      code: "invalid_server_url",
    });
  }
  return parsed.origin;
}

function serverApiCategory(path: string): string {
  if (path === "/health") return "health";
  if (path === "/v1/auth/login") return "login";
  if (path === "/v1/auth/register") return "register";
  if (path === "/v1/auth/logout") return "logout";
  if (path === "/v1/auth/me") return "me";
  if (path === "/v1/auth/tokens" || path.startsWith("/v1/auth/tokens/")) return "tokens";
  if (path === "/v1/keys" || path === "/v1/keys/claim") return "keys";
  if (path === "/v1/relay/sessions" || path.startsWith("/v1/relay/sessions/")) {
    return "relay_ticket";
  }
  if (path.startsWith("/v1/harnesses/")) return "relay_policy";
  return "server_other";
}

function invalidServerResponse(message: string): ServerClientError {
  return new ServerClientError(message, {
    status: 200,
    code: "invalid_response",
  });
}

function isRecord(value: unknown): value is Record<string, unknown> {
  return Boolean(value) && typeof value === "object" && !Array.isArray(value);
}

function validateServerUser(raw: unknown): ServerUser {
  if (!isRecord(raw)) throw invalidServerResponse("Server 响应缺少用户信息");
  if (
    typeof raw.id !== "string" ||
    !raw.id ||
    typeof raw.email !== "string" ||
    typeof raw.created_at !== "string"
  ) {
    throw invalidServerResponse("Server 用户信息响应无效");
  }
  if (raw.role !== undefined && typeof raw.role !== "string") {
    throw invalidServerResponse("Server 用户角色字段无效");
  }
  return raw as unknown as ServerUser;
}

function validateAuthResponse(raw: unknown): ServerAuthResponse {
  if (!isRecord(raw)) throw invalidServerResponse("Server 登录响应无效");
  validateServerUser(raw.user);
  for (const field of [
    "session_id",
    "expires_at",
    "csrf_token",
    "token",
    "token_kind",
    "client_id",
    "client_credential",
  ]) {
    const value = raw[field];
    if (value !== undefined && value !== null && typeof value !== "string") {
      throw invalidServerResponse(`Server 登录响应字段 ${field} 无效`);
    }
  }
  return raw as unknown as ServerAuthResponse;
}

function validateMeResponse(raw: unknown): ServerMeResponse {
  if (!isRecord(raw)) throw invalidServerResponse("Server 会话响应无效");
  validateServerUser(raw.user);
  if (!isRecord(raw.session)) throw invalidServerResponse("Server 会话响应缺少 session");
  const session = raw.session;
  if (
    typeof session.id !== "string" ||
    typeof session.kind !== "string" ||
    !Array.isArray(session.scopes) ||
    typeof session.created_at !== "string" ||
    typeof session.expires_at !== "string"
  ) {
    throw invalidServerResponse("Server 会话响应字段无效");
  }
  return raw as unknown as ServerMeResponse;
}

function validateKeysResponse(raw: unknown): KeysResponse {
  if (!isRecord(raw) || !Array.isArray(raw.keys)) {
    throw invalidServerResponse("Server 设备列表响应无效");
  }
  for (const key of raw.keys) {
    if (
      !isRecord(key) ||
      typeof key.id !== "string" ||
      typeof key.harness_id !== "string"
    ) {
      throw invalidServerResponse("Server 设备列表包含无效条目");
    }
  }
  return raw as unknown as KeysResponse;
}

function readCookie(name: string): string | null {
  if (typeof document === "undefined" || !document.cookie) return null;
  for (const part of document.cookie.split(";")) {
    const [key, ...rest] = part.trim().split("=");
    if (key === name) return decodeURIComponent(rest.join("="));
  }
  return null;
}

export interface ServerClientOptions {
  baseUrl?: string;
  bearer?: string | null;
  csrf?: string | null;
  useCookies?: boolean;
  fetchImpl?: typeof fetch;
  /** Diagnostic operation id; fixed metadata only. */
  op?: string;
}

export class ServerClient {
  private baseUrl: string;
  private bearer: string | null;
  private csrf: string | null;
  private useCookies: boolean;
  private fetchImpl: typeof fetch;
  private diagOp: string;

  constructor(options: ServerClientOptions = {}) {
    this.baseUrl = normalizeBaseUrl(options.baseUrl);
    this.bearer = options.bearer ?? null;
    this.csrf = options.csrf ?? null;
    this.useCookies = options.useCookies ?? true;
    // Browser `fetch` must keep Window as `this`. Calling the unbound function as
    // `this.fetchImpl(...)` throws "Failed to execute 'fetch' on 'Window': Illegal invocation".
    this.fetchImpl = (options.fetchImpl ?? globalThis.fetch).bind(globalThis);
    this.diagOp = options.op ?? "server";
  }

  setBaseUrl(raw: string | undefined): void {
    this.baseUrl = normalizeBaseUrl(raw);
  }

  getBaseUrl(): string {
    return this.baseUrl;
  }

  setBearer(token: string | null): void {
    this.bearer = token;
    if (token) this.useCookies = false;
  }

  getBearer(): string | null {
    return this.bearer;
  }

  setCsrf(token: string | null): void {
    this.csrf = token;
  }

  setUseCookies(enabled: boolean): void {
    this.useCookies = enabled;
  }

  private async request<T>(
    path: string,
    options: {
      method?: string;
      body?: unknown;
      token?: string | null;
      validate?: (payload: unknown) => T;
    } = {},
  ): Promise<T> {
    const started = Date.now();
    const api = serverApiCategory(path);
    let status: number | null = null;
    let readResult: DiagReadResult = "skipped";
    let bytes: number | null = null;
    let jsonTop: DiagJsonTopType | null = null;
    let endReason = "network_error";
    try {
      const method = options.method ?? (options.body !== undefined ? "POST" : "GET");
      const headers: Record<string, string> = { Accept: "application/json" };
      if (options.body !== undefined) headers["content-type"] = "application/json";
      const bearer = options.token !== undefined ? options.token : this.bearer;
      if (bearer) {
        headers.Authorization = `Bearer ${bearer}`;
      } else if (this.useCookies) {
        const csrf = this.csrf ?? readCookie("xg_csrf");
        if (csrf && method !== "GET" && method !== "HEAD") {
          headers["X-CSRF-Token"] = csrf;
        }
      }
      let response: Response;
      try {
        response = await this.fetchImpl(`${this.baseUrl}${path}`, {
          method,
          headers,
          body: options.body === undefined ? undefined : JSON.stringify(options.body),
          credentials: bearer ? "omit" : this.useCookies ? "include" : "omit",
          redirect: "error",
        });
      } catch (failure) {
        const detail = failure instanceof Error ? failure.message : String(failure);
        endReason = "network_error";
        throw new ServerClientError(`无法连接到 Server：${detail}`, {
          code: "network_error",
          network: true,
        });
      }
      status = response.status;
      let text = "";
      try {
        text = await response.text();
        readResult = "ok";
        bytes = utf8ByteLength(text);
        jsonTop = jsonTopType(text);
      } catch (failure) {
        readResult = "error";
        endReason = "read_error";
        const detail = failure instanceof Error ? failure.message : String(failure);
        throw new ServerClientError(`读取 Server 响应失败：${detail}`, {
          status: response.status,
          code: "network_error",
          network: true,
        });
      }
      let payload: unknown = null;
      if (text) {
        try {
          payload = JSON.parse(text);
        } catch {
          if (response.ok) {
            endReason = "invalid_json";
            throw new ServerClientError("Server 返回了无效 JSON", {
              status: response.status,
              code: "invalid_response",
            });
          }
          payload = null;
        }
      }
      if (!response.ok) {
        endReason = "http_error";
        if (payload && typeof payload === "object") {
          const record = payload as Record<string, unknown>;
          if (typeof record.message === "string" && record.message) {
            throw new ServerClientError(record.message, {
              status: response.status,
              code:
                typeof record.code === "string" && record.code
                  ? record.code
                  : `http_${response.status}`,
            });
          }
          if (typeof record.error === "string" && record.error) {
            throw new ServerClientError(record.error, {
              status: response.status,
              code: `http_${response.status}`,
            });
          }
        }
        throw new ServerClientError(
          text.trim() || response.statusText || `HTTP ${response.status}`,
          { status: response.status, code: `http_${response.status}` },
        );
      }
      if (options.validate) {
        try {
          const validated = options.validate(payload);
          endReason = "ok";
          return validated;
        } catch (failure) {
          endReason = "invalid_payload";
          throw failure;
        }
      }
      endReason = "ok";
      return payload as T;
    } catch (failure) {
      if (failure instanceof ServerClientError) {
        if (endReason === "ok") {
          endReason =
            failure.code === "invalid_response"
              ? "invalid_response"
              : failure.network
                ? failure.code === "timeout"
                  ? "timeout"
                  : "network_error"
                : failure.status !== null && failure.status >= 400
                  ? "http_error"
                  : "client_error";
        }
      }
      throw failure;
    } finally {
      diagRequest(this.diagOp, {
        api,
        status,
        durationMs: Math.max(0, Date.now() - started),
        readResult,
        bytes,
        jsonTop,
        endReason,
      });
    }
  }

  async register(
    email: string,
    password: string,
    inviteCode: string,
    client: "web" | "desktop" = "web",
    clientInstall?: string | null,
  ): Promise<ServerAuthResponse> {
    const result = await this.request<ServerAuthResponse>("/v1/auth/register", {
      body: {
        email,
        password,
        invite_code: inviteCode,
        client,
        ...(clientInstall?.trim() ? { client_install: clientInstall.trim() } : {}),
      },
      token: null,
      validate: validateAuthResponse,
    });
    this.acceptAuthResponse(result);
    return result;
  }

  async login(
    email: string,
    password: string,
    client: "web" | "desktop" = "web",
    clientInstall?: string | null,
  ): Promise<ServerAuthResponse> {
    const result = await this.request<ServerAuthResponse>("/v1/auth/login", {
      body: {
        email,
        password,
        client,
        ...(clientInstall?.trim() ? { client_install: clientInstall.trim() } : {}),
      },
      token: null,
      validate: validateAuthResponse,
    });
    this.acceptAuthResponse(result);
    return result;
  }

  private acceptAuthResponse(result: ServerAuthResponse): void {
    if (result.token) {
      this.bearer = result.token;
      this.useCookies = false;
    }
    if (result.csrf_token) {
      this.csrf = result.csrf_token;
      this.useCookies = true;
    }
  }

  async logout(): Promise<void> {
    try {
      await this.request<{ ok: boolean }>("/v1/auth/logout", { method: "POST", body: {} });
    } finally {
      this.bearer = null;
      this.csrf = null;
    }
  }

  async me(): Promise<ServerMeResponse> {
    return this.request<ServerMeResponse>("/v1/auth/me", {
      validate: validateMeResponse,
    });
  }

  /**
   * Unauthenticated liveness probe. Prefers `GET /health` (HTTP 200 `{ok:true}`)
   * and only on HTTP 404 or a non-timeout network/CORS failure checks
   * `GET /v1/auth/me` for the exact anonymous 401 `{code:"unauthorized"}`
   * response. Never sends Authorization or cookies, never follows redirects,
   * and shares one 5 second timeout across both.
   */
  async health(): Promise<{ ok: true; latencyMs: number }> {
    const controller = new AbortController();
    const timeout = setTimeout(() => controller.abort(), 5000);
    (timeout as unknown as { unref?: () => void }).unref?.();
    const started = Date.now();
    const timeoutError = () =>
      new ServerClientError("连接 Server 超时", {
        code: "timeout",
        network: true,
      });
    const requestProbe = async (
      path: string,
    ): Promise<{ status: number; text: string }> => {
      const probeStarted = Date.now();
      const api = path === "/health" ? "health" : "anonymous_me";
      let status: number | null = null;
      let readResult: DiagReadResult = "skipped";
      let bytes: number | null = null;
      let jsonTop: DiagJsonTopType | null = null;
      let endReason = "network_error";
      try {
        try {
          const response = await this.fetchImpl(`${this.baseUrl}${path}`, {
            method: "GET",
            headers: { Accept: "application/json" },
            credentials: "omit",
            redirect: "error",
            signal: controller.signal,
          });
          status = response.status;
          let text = "";
          try {
            text = await response.text();
            readResult = "ok";
            bytes = utf8ByteLength(text);
            jsonTop = jsonTopType(text);
          } catch (failure) {
            readResult = "error";
            endReason = "read_error";
            if (controller.signal.aborted) throw timeoutError();
            const detail =
              failure instanceof Error ? failure.message : String(failure);
            throw new ServerClientError(`无法连接到 Server（${path}）：${detail}`, {
              code: "network_error",
              network: true,
            });
          }
          endReason = response.ok ? "ok" : "http_error";
          return { status: response.status, text };
        } catch (failure) {
          if (failure instanceof ServerClientError) throw failure;
          if (controller.signal.aborted) {
            endReason = "timeout";
            throw timeoutError();
          }
          const detail = failure instanceof Error ? failure.message : String(failure);
          throw new ServerClientError(`无法连接到 Server（${path}）：${detail}`, {
            code: "network_error",
            network: true,
          });
        }
      } finally {
        diagRequest(this.diagOp, {
          api,
          status,
          durationMs: Math.max(0, Date.now() - probeStarted),
          readResult,
          bytes,
          jsonTop,
          endReason,
        });
      }
    };

    try {
      let primary: { status: number; text: string } | null = null;
      let primaryNetworkError: ServerClientError | null = null;
      try {
        primary = await requestProbe("/health");
      } catch (failure) {
        if (
          failure instanceof ServerClientError &&
          failure.network &&
          failure.code !== "timeout"
        ) {
          primaryNetworkError = failure;
        } else {
          throw failure;
        }
      }
      const needsFallback =
        primaryNetworkError !== null || primary?.status === 404;
      if (needsFallback) {
        const fallback = await requestProbe("/v1/auth/me");
        const primaryDetail = primaryNetworkError
          ? primaryNetworkError.message
          : `/health 返回 HTTP ${primary?.status ?? 0}`;
        if (fallback.status === 401) {
          let payload: unknown = null;
          try {
            payload = fallback.text ? JSON.parse(fallback.text) : null;
          } catch {
            payload = null;
          }
          if (
            payload &&
            typeof payload === "object" &&
            (payload as Record<string, unknown>).code === "unauthorized"
          ) {
            return { ok: true, latencyMs: Math.max(0, Date.now() - started) };
          }
          throw new ServerClientError(
            `Server 可达性检查失败：${primaryDetail}，/v1/auth/me 返回 HTTP 401 但响应无效`,
            { status: 401, code: "invalid_probe_response" },
          );
        }
        throw new ServerClientError(
          `${
            fallback.status === 404
              ? "Server API 接口不存在"
              : "Server 可达性检查失败"
          }：${primaryDetail}，/v1/auth/me 返回 HTTP ${fallback.status}`,
          {
            status: fallback.status,
            code:
              fallback.status === 404
                ? "api_not_found"
                : `http_${fallback.status}`,
          },
        );
      }
      if (!primary) {
        throw new ServerClientError("Server 健康检查响应无效", {
          status: 200,
          code: "invalid_health_response",
        });
      }
      if (primary.status !== 200) {
        throw new ServerClientError(
          `Server 健康检查返回 HTTP ${primary.status}（/health）`,
          {
            status: primary.status,
            code: `http_${primary.status}`,
          },
        );
      }
      let payload: unknown = null;
      try {
        payload = primary.text ? JSON.parse(primary.text) : null;
      } catch {
        payload = null;
      }
      if (
        !payload ||
        typeof payload !== "object" ||
        (payload as Record<string, unknown>).ok !== true
      ) {
        throw new ServerClientError("Server 健康检查响应无效", {
          status: 200,
          code: "invalid_health_response",
        });
      }
      return { ok: true, latencyMs: Math.max(0, Date.now() - started) };
    } finally {
      clearTimeout(timeout);
    }
  }

  async listTokens(): Promise<TokenListResponse> {
    return this.request<TokenListResponse>("/v1/auth/tokens");
  }

  async createToken(input: {
    name?: string;
    scopes?: string[];
    expires_in_days?: number;
  }): Promise<CreateTokenResponse> {
    return this.request<CreateTokenResponse>("/v1/auth/tokens", {
      method: "POST",
      body: input,
    });
  }

  async deleteToken(id: string): Promise<void> {
    await this.request(`/v1/auth/tokens/${encodeURIComponent(id)}`, {
      method: "DELETE",
    });
  }

  async claimKey(apiKey: string): Promise<ClaimResponse> {
    return this.request<ClaimResponse>("/v1/keys/claim", {
      method: "POST",
      body: { api_key: apiKey },
    });
  }

  async listKeys(): Promise<KeysResponse> {
    return this.request<KeysResponse>("/v1/keys", {
      validate: validateKeysResponse,
    });
  }

  async createRelaySession(input: { harness_id: string; key_id: string }): Promise<RelaySession> {
    return this.request<RelaySession>("/v1/relay/sessions", {
      method: "POST",
      body: input,
    });
  }

  async renewRelaySession(id: string): Promise<RelaySessionRenewal> {
    return this.request<RelaySessionRenewal>(
      `/v1/relay/sessions/${encodeURIComponent(id)}/renew`,
      { method: "POST", body: {} },
    );
  }

  async endRelaySession(id: string): Promise<void> {
    await this.request(`/v1/relay/sessions/${encodeURIComponent(id)}`, {
      method: "DELETE",
    });
  }

  /** Owner-only revoke/re-approve (does not replace local device consent). */
  async setHarnessRelayPolicy(
    harnessId: string,
    input: { action: "revoke" | "approve"; expected_epoch: number },
  ): Promise<{ relay: RelayPolicyView }> {
    return this.request(`/v1/harnesses/${encodeURIComponent(harnessId)}/relay-policy`, {
      method: "PUT",
      body: input,
    });
  }
}

/** Node key management via the Harness `/api/node/*` endpoints. */
export interface NodeKeyMeta {
  id: string;
  name: string;
  created_at: string;
  revoked_at: string | null;
  last_used_at: string | null;
  default: boolean;
}

export interface NodeKeyListResponse {
  revision: number;
  keys: NodeKeyMeta[];
}

export interface NodeKeyCreateResponse {
  revision: number;
  key: NodeKeyMeta;
  token: string;
  token_once: boolean;
}

export interface NodeKeyResponse {
  revision: number;
  key: NodeKeyMeta;
}

export interface NodeStatusResponse {
  harness_id: string;
  revision: number;
  server_url: string | null;
  harness_name: string | null;
  enrolled: boolean;
  enrolled_at: string | null;
  last_synced_revision: number | null;
  last_sync_at: string | null;
  last_sync_error: string | null;
  last_health_ok?: boolean | null;
  last_health_at?: string | null;
  last_health_error?: string | null;
  lan_enabled: boolean;
  tls: boolean;
  relay: NodeRelayStatus;
}

export interface NodeLanStatus {
  enabled: boolean;
  listening: boolean;
  port: number | null;
  error: string | null;
  managed_by_cli: boolean;
  tls_ready: boolean;
}

export interface NodeRelayStatus {
  enabled: boolean;
  effective: boolean;
  status: RelayStatus | string;
  reason_code?: string | null;
  public_origin?: string | null;
  last_connected_at?: string | null;
  retry_at?: string | null;
  managed_by_env: boolean;
}

export interface NodeTestServerResponse {
  ok: boolean;
  latency_ms: number;
  error?: string | null;
}
