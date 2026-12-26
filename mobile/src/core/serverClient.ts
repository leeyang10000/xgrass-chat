import { base64ToBytes, utf8Decode, utf8Encode } from './bytes';
import {
  DEV_DEFAULT_SERVER_URL,
  normalizeServerUrl,
  RELEASE_SERVER_URL,
  serverAllowsHttp,
} from './config';
import {
  ClaimedKey,
  DeviceInfo,
  deviceInfoFromJson,
  HealthResult,
  parseClaimedKey,
  RelaySession,
  ServerAuth,
  ServerMe,
  ServerUser,
} from './models';
import {
  bool,
  JsonObject,
  obj,
  objectArray,
  parseJsonObject,
  str,
  strOrNull,
} from './json';
import { ServerError, serverErrorFromPayload } from './errors';
import { bytesToBase64 } from './bytes';
import {
  HttpTransport,
  HttpResponse,
} from './transport';

export interface ServerClientOptions {
  baseUrl: string;
  token?: string | null;
  transport: HttpTransport;
  isRelease?: boolean;
  allowHttp?: boolean;
  clientPlatform: 'android' | 'ios';
  /** Defaults to 20s; health probe uses 5s. */
  timeoutMs?: number;
}

export class ServerClient {
  readonly baseUrl: string;
  private readonly transport: HttpTransport;
  private readonly isRelease: boolean;
  private readonly allowHttp: boolean;
  private readonly clientPlatform: 'android' | 'ios';
  private readonly timeoutMs: number;
  private token: string | null;

  constructor(options: ServerClientOptions) {
    this.isRelease = Boolean(options.isRelease);
    this.allowHttp = Boolean(options.allowHttp) || serverAllowsHttp(options.baseUrl, this.isRelease);
    this.baseUrl = normalizeServerUrl(options.baseUrl, { allowHttp: this.allowHttp });
    this.transport = options.transport;
    this.clientPlatform = options.clientPlatform;
    this.token = options.token ?? null;
    this.timeoutMs = options.timeoutMs ?? 20_000;
  }

  setBearer(token: string | null) {
    this.token = token;
  }

  private async request(
    method: string,
    path: string,
    body: JsonObject | null = null,
    options: { auth?: boolean; timeoutMs?: number; extraHeaders?: Record<string, string>; includeSetCookies?: boolean } = {},
  ): Promise<HttpResponse> {
    const auth = options.auth !== false;
    const headers: Record<string, string> = {
      Accept: 'application/json',
      'X-Xgrass-Client': this.clientPlatform,
      ...(options.extraHeaders ?? {}),
    };
    if (auth && this.token) headers.Authorization = `Bearer ${this.token}`;
    let bodyText: string | null = null;
    if (body != null) {
      bodyText = JSON.stringify(body);
      headers['Content-Type'] = 'application/json; charset=utf-8';
    } else if (method === 'POST' || method === 'PUT' || method === 'PATCH') {
      bodyText = '{}';
      headers['Content-Type'] = 'application/json; charset=utf-8';
    }
    let response: HttpResponse;
    try {
      response = await this.transport.request({
        method,
        url: `${this.baseUrl}${path}`,
        headers,
        bodyBase64: bodyText != null ? bytesToBase64(utf8Encode(bodyText)) : null,
        timeoutMs: options.timeoutMs ?? this.timeoutMs,
        followRedirects: false,
        includeSetCookies: options.includeSetCookies,
        allowLoopbackHttp: this.allowHttp,
        phase: path === '/health' ? 'AUTH' : 'BUSINESS',
      });
    } catch (error) {
      if (error instanceof ServerError) throw error;
      const message = error instanceof Error ? error.message : String(error);
      throw new ServerError(`无法连接到 Server：${message}`, {
        code: 'network_error',
        network: true,
      });
    }
    const payload = parseJsonObject(response.bodyText);
    if (response.status < 200 || response.status >= 300) {
      throw serverErrorFromPayload(
        response.status,
        response.statusText,
        response.bodyText,
        payload ?? undefined,
      );
    }
    return response;
  }

  private async requestJson(
    method: string,
    path: string,
    body: JsonObject | null = null,
    options: { auth?: boolean; timeoutMs?: number; extraHeaders?: Record<string, string> } = {},
  ): Promise<JsonObject | null> {
    const response = await this.request(method, path, body, options);
    if (!response.bodyText.trim()) return null;
    const parsed = parseJsonObject(response.bodyText);
    if (!parsed) {
      throw new ServerError('Server 返回无法解析的响应', { code: 'invalid_response' });
    }
    return parsed;
  }

  async health(): Promise<HealthResult> {
    const started = Date.now();
    try {
      const response = await this.request('GET', '/health', null, {
        auth: false,
        timeoutMs: 5000,
      });
      const payload = parseJsonObject(response.bodyText);
      if (response.status !== 200 || !payload || payload.ok !== true) {
        return {
          ok: false,
          latencyMs: Date.now() - started,
          error: 'Server 健康检查响应无效',
        };
      }
      return { ok: true, latencyMs: Date.now() - started, error: null };
    } catch (error) {
      const latencyMs = Date.now() - started;
      if (error instanceof ServerError) {
        return {
          ok: false,
          latencyMs,
          error: error.network ? `无法连接 Server：${error.message}` : error.message,
        };
      }
      return {
        ok: false,
        latencyMs,
        error: error instanceof Error ? error.message : '无法连接 Server',
      };
    }
  }

  private parseAuth(payload: JsonObject): ServerAuth {
    const token =
      strOrNull(payload, 'token') ??
      strOrNull(payload, 'access_token') ??
      (obj(payload, 'session') ? strOrNull(obj(payload, 'session'), 'token') : null);
    if (!token) {
      const hasWebSession =
        Boolean(obj(payload, 'user')) ||
        payload.csrf_token != null ||
        Boolean(strOrNull(payload, 'session_id')) ||
        Boolean(obj(payload, 'session'));
      throw new ServerError(
        hasWebSession
          ? '当前 Server 返回网页会话签名，需要支持原生客户端的 Server'
          : 'Server 未返回 Bearer session',
        { code: hasWebSession ? 'web_session_not_supported' : 'invalid_response' },
      );
    }
    const userObj = obj(payload, 'user');
    if (!userObj) throw new ServerError('登录响应缺少用户', { code: 'invalid_response' });
    return {
      user: parseServerUser(userObj),
      token,
      sessionId: str(payload, 'session_id'),
      expiresAt: str(payload, 'expires_at'),
    };
  }

  async login(email: string, password: string): Promise<ServerAuth> {
    const payload = await this.requestJson(
      'POST',
      '/v1/auth/login',
      {
        email: email.trim(),
        password,
        client: this.clientPlatform,
      },
      { auth: false },
    );
    if (!payload) throw new ServerError('登录响应为空', { code: 'invalid_response' });
    return this.parseAuth(payload);
  }

  async register(email: string, password: string, inviteCode: string): Promise<ServerAuth> {
    const payload = await this.requestJson(
      'POST',
      '/v1/auth/register',
      {
        email: email.trim(),
        password,
        invite_code: inviteCode.trim(),
        client: this.clientPlatform,
      },
      { auth: false },
    );
    if (!payload) throw new ServerError('注册响应为空', { code: 'invalid_response' });
    return this.parseAuth(payload);
  }

  async me(): Promise<ServerMe> {
    const payload = await this.requestJson('GET', '/v1/auth/me');
    if (!payload) throw new ServerError('会话响应为空', { code: 'invalid_response' });
    const userObj = obj(payload, 'user');
    if (!userObj) throw new ServerError('会话响应缺少用户', { code: 'invalid_response' });
    const sessionObj = obj(payload, 'session') ?? {};
    return {
      user: parseServerUser(userObj),
      sessionId: str(sessionObj, 'id'),
      kind: str(sessionObj, 'kind'),
    };
  }

  async logout(): Promise<void> {
    try {
      await this.requestJson('POST', '/v1/auth/logout', {});
    } finally {
      this.token = null;
    }
  }

  async listKeys(): Promise<ClaimedKey[]> {
    const payload = await this.requestJson('GET', '/v1/keys');
    return objectArray(payload, 'keys').map(parseClaimedKey);
  }

  async claimKey(apiKey: string): Promise<ClaimedKey> {
    const payload = await this.requestJson('POST', '/v1/keys/claim', {
      api_key: apiKey.trim(),
    });
    const key = payload ? obj(payload, 'key') : null;
    if (!key) throw new ServerError('认领响应缺少 key', { code: 'invalid_response' });
    return parseClaimedKey(key);
  }

  async createRelaySession(harnessId: string, keyId: string): Promise<RelaySession> {
    const payload = await this.requestJson('POST', '/v1/relay/sessions', {
      harness_id: harnessId,
      key_id: keyId,
    });
    if (!payload) throw new ServerError('中继会话响应为空', { code: 'invalid_response' });
    const id = str(payload, 'id');
    const accessToken = str(payload, 'access_token');
    if (!id || !accessToken) {
      throw new ServerError('中继会话缺少 id 或 access_token', { code: 'invalid_response' });
    }
    return {
      id,
      accessToken,
      expiresAt: strOrNull(payload, 'expires_at'),
      renewAfter: strOrNull(payload, 'renew_after'),
    };
  }

  async renewRelaySession(id: string): Promise<RelaySession> {
    const payload = await this.requestJson(
      'POST',
      `/v1/relay/sessions/${encodeURIComponent(id)}/renew`,
      {},
    );
    if (!payload) throw new ServerError('中继续期响应为空', { code: 'invalid_response' });
    const accessToken = str(payload, 'access_token');
    if (!accessToken) throw new ServerError('中继续期缺少 access_token', { code: 'invalid_response' });
    return {
      id: str(payload, 'id', id),
      accessToken,
      expiresAt: strOrNull(payload, 'expires_at'),
      renewAfter: strOrNull(payload, 'renew_after'),
    };
  }

  async endRelaySession(id: string): Promise<void> {
    await this.requestJson('DELETE', `/v1/relay/sessions/${encodeURIComponent(id)}`);
  }

  async registerDevice(
    deviceId: string,
    pushProvider: 'fcm' | 'none',
    pushToken: string | null = null,
  ): Promise<DeviceInfo | null> {
    const body: JsonObject = {
      platform: this.clientPlatform,
      device_id: deviceId,
      push_provider: pushProvider,
    };
    if (pushProvider === 'fcm' && pushToken) body.push_token = pushToken;
    const payload = await this.requestJson('POST', '/v1/devices', body);
    const device = payload ? obj(payload, 'device') : null;
    return device ? deviceInfoFromJson(device) : null;
  }

  async listDevices(): Promise<DeviceInfo[]> {
    const payload = await this.requestJson('GET', '/v1/devices');
    return objectArray(payload, 'devices').map(deviceInfoFromJson);
  }

  async deleteDevice(id: string): Promise<void> {
    await this.requestJson('DELETE', `/v1/devices/${encodeURIComponent(id)}`);
  }
}

export function parseServerUser(o: JsonObject): ServerUser {
  return {
    id: str(o, 'id'),
    email: str(o, 'email'),
    createdAt: str(o, 'created_at'),
    role: str(o, 'role', 'user'),
  };
}

export { RELEASE_SERVER_URL, DEV_DEFAULT_SERVER_URL };
