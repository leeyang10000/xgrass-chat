import {
  base64ToBytes,
  bytesToBase64,
  utf8Decode,
  utf8Encode,
} from './bytes';
import {
  HarnessError,
  errorFromPayload,
  AbortedError,
} from './errors';
import {
  JsonObject,
  parseJsonObject,
  str,
  strOrNull,
} from './json';
import {
  ArchiveDirectory,
  parseRemoteArchiveList,
} from './archive';
import {
  ChatEvent,
  CreatedNodeKey,
  NodeMeta,
  parseChatEvent,
  parseNodeMeta,
} from './models';
import { SseParser } from './sse';
import {
  HttpRequestSpec,
  HttpResponse,
  HttpTransport,
  TlsVerifyResult,
} from './transport';
import { RelayAccess } from './relay';
import { joinUrl, parseBaseUrl, ParsedBaseUrl } from './url';

export interface HarnessClientOptions {
  origin: string;
  token?: string | null;
  transport: HttpTransport;
  pinnedCertPem?: string | null;
  allowLoopbackHttp?: boolean;
  relayAccess?: RelayAccess | null;
  timeoutMs?: number;
}

export interface ExchangeHttpResult {
  status: number;
  statusText: string;
  bodyText: string;
  setCookies: string[];
}

export interface AttachmentBytes {
  bytes: Uint8Array;
  contentType: string;
  declaredLength: number;
  status: number;
}

export interface DownloadedAttachment {
  path: string | null;
  size: number;
  contentType: string;
  status: number;
}

export interface SubscribeOptions {
  backoffMs?: number[];
  onReconnected?: () => Promise<void> | void;
  onStatus?: (status: string) => void;
  onEvent: (event: ChatEvent) => void | Promise<void>;
}

export function validateNodeMeta(payload: JsonObject): NodeMeta {
  const protocol = payload.protocol_version;
  if (protocol !== 1) {
    throw new HarnessError(
      `节点协议版本不兼容：需要 1，节点返回 ${String(protocol ?? '')}`,
      { code: 'protocol_mismatch', source: 'NODE', phase: 'AUTH' },
    );
  }
  const harnessId = strOrNull(payload, 'harness_id') ?? '';
  if (!harnessId) {
    throw new HarnessError('节点 meta 缺少 harness_id', {
      code: 'invalid_meta',
      source: 'NODE',
      phase: 'AUTH',
    });
  }
  try {
    return parseNodeMeta(payload);
  } catch (error) {
    throw new HarnessError(
      error instanceof Error ? error.message : '节点 meta 无效',
      { code: 'invalid_meta', source: 'NODE', phase: 'AUTH' },
    );
  }
}

function headerValue(response: HttpResponse, name: string): string {
  const lower = name.toLowerCase();
  for (const [key, value] of Object.entries(response.headers)) {
    if (key.toLowerCase() === lower) return value;
  }
  return '';
}

function responseBytes(response: HttpResponse): Uint8Array {
  if (response.bodyBase64 != null) return base64ToBytes(response.bodyBase64);
  return utf8Encode(response.bodyText ?? '');
}

export class HarnessClient {
  readonly base: ParsedBaseUrl;
  readonly baseUrl: string;
  private readonly token: string | null;
  private readonly transport: HttpTransport;
  private readonly pinnedCertPem: string | null;
  private readonly allowLoopbackHttp: boolean;
  private readonly relayAccess: RelayAccess | null;
  private readonly timeoutMs: number;

  constructor(options: HarnessClientOptions) {
    this.allowLoopbackHttp = Boolean(options.allowLoopbackHttp);
    this.base = parseBaseUrl(options.origin, {
      allowHttp: this.allowLoopbackHttp,
      allowPathPrefix: true,
    });
    this.baseUrl = this.base.base;
    this.token = options.token ?? null;
    this.transport = options.transport;
    this.pinnedCertPem = options.pinnedCertPem ?? null;
    this.relayAccess = options.relayAccess ?? null;
    this.timeoutMs = options.timeoutMs ?? 45_000;
  }

  private validatePath(path: string): string {
    if (
      path.startsWith('http://') ||
      path.startsWith('https://') ||
      path.startsWith('//') ||
      path.includes('\r') ||
      path.includes('\n')
    ) {
      throw new HarnessError('节点请求只能使用受控的 API 路径', {
        code: 'invalid_node_url',
        source: 'CLIENT',
      });
    }
    return path.startsWith('/') ? path : `/${path}`;
  }

  private async authHeaders(
    path: string,
    tokenOverride: string | null = null,
  ): Promise<Record<string, string>> {
    const headers: Record<string, string> = {};
    if (path.startsWith('/api/') && tokenOverride !== null) {
      headers.Authorization = `Bearer ${tokenOverride}`;
    } else if (path.startsWith('/api/') && this.token) {
      headers.Authorization = `Bearer ${this.token}`;
    }
    if (
      this.relayAccess &&
      tokenOverride === null &&
      path.startsWith('/api/') &&
      !path.startsWith('/api/node')
    ) {
      try {
        const ticket = await this.relayAccess.ensureToken();
        headers['X-Xgrass-Relay-Access'] = ticket;
      } catch (error) {
        const message = error instanceof Error ? error.message : String(error);
        const status =
          error && typeof error === 'object' && 'status' in error
            ? ((error as { status?: number | null }).status ?? null)
            : null;
        const code =
          error && typeof error === 'object' && 'code' in error
            ? ((error as { code?: string }).code ?? 'relay_upstream')
            : 'relay_upstream';
        throw new HarnessError(`无法获取远程访问票据：${message}`, {
          status: null,
          code: 'relay_ticket_failed',
          network: status == null,
          source: 'RELAY_TICKET',
          phase: 'AUTH',
          upstreamStatus: status,
          upstreamCode: code,
        });
      }
    }
    return headers;
  }

  async requestJson(
    method: string,
    rawPath: string,
    body: JsonObject | null = null,
    options: {
      tokenOverride?: string | null;
      extraHeaders?: Record<string, string>;
      phase?: HttpRequestSpec['phase'];
      timeoutMs?: number;
      accept?: string;
    } = {},
  ): Promise<JsonObject | null> {
    const path = this.validatePath(rawPath);
    const url = `${this.baseUrl}${path}`;
    const headers: Record<string, string> = {
      Accept: options.accept ?? 'application/json',
      ...(await this.authHeaders(path, options.tokenOverride ?? null)),
      ...(options.extraHeaders ?? {}),
    };
    let bodyText: string | null = null;
    if (body != null) {
      bodyText = JSON.stringify(body);
      headers['Content-Type'] = 'application/json; charset=utf-8';
    } else if (method === 'POST' || method === 'PUT' || method === 'PATCH') {
      bodyText = '{}';
      headers['Content-Type'] = 'application/json; charset=utf-8';
    }
    const spec: HttpRequestSpec = {
      method,
      url,
      headers,
      bodyBase64: bodyText != null ? bytesToBase64(utf8Encode(bodyText)) : null,
      timeoutMs: options.timeoutMs ?? this.timeoutMs,
      followRedirects: false,
      pinnedCertPem: this.pinnedCertPem,
      allowLoopbackHttp: this.allowLoopbackHttp,
      phase: options.phase ?? 'BUSINESS',
    };
    let response: HttpResponse;
    try {
      response = await this.transport.request(spec);
    } catch (error) {
      if (error instanceof HarnessError) throw error;
      if (error instanceof AbortedError) throw error;
      throw new HarnessError(
        `无法连接到节点：${error instanceof Error ? error.message : String(error)}`,
        {
          code: 'network_error',
          network: true,
          source: 'NETWORK',
          phase: options.phase === 'SSE' ? 'SSE' : options.phase === 'ATTACHMENT' ? 'ATTACHMENT' : 'BUSINESS',
        },
      );
    }
    const phase = options.phase ?? 'BUSINESS';
    if (response.status >= 300 && response.status < 400) {
      throw new HarnessError('节点响应重定向已被拒绝', {
        status: response.status,
        code: 'redirect_blocked',
        source: 'NODE',
        phase,
      });
    }
    if (response.status < 200 || response.status >= 300) {
      const err = errorFromPayload(
        response.status,
        response.statusText,
        response.bodyText,
        parseJsonObject(response.bodyText) ?? undefined,
        phase === 'AUTH'
          ? 'AUTH'
          : phase === 'ATTACHMENT'
            ? 'ATTACHMENT'
            : phase === 'SSE'
              ? 'SSE'
              : 'BUSINESS',
      );
      // Relay ticket failures are not node credential rejections.
      if (phase === 'AUTH' && response.status === 401) err.source = 'NODE';
      throw err;
    }
    if (!response.bodyText.trim()) return null;
    const parsed = parseJsonObject(response.bodyText);
    if (!parsed) {
      throw new HarnessError('节点返回无法解析的 JSON', {
        status: response.status,
        code: 'invalid_response',
        source: 'NODE',
        phase: phase === 'AUTH' ? 'AUTH' : 'BUSINESS',
      });
    }
    return parsed;
  }

  async getJson(path: string, options?: Parameters<HarnessClient['requestJson']>[3]) {
    const parsedPath = this.validatePath(path);
    return this.requestJson('GET', parsedPath, null, options);
  }

  async postJson(path: string, body: JsonObject = {}, options?: Parameters<HarnessClient['requestJson']>[3]) {
    return this.requestJson('POST', this.validatePath(path), body, options);
  }

  async deleteJson(path: string, options?: Parameters<HarnessClient['requestJson']>[3]) {
    return this.requestJson('DELETE', this.validatePath(path), null, options);
  }

  async fetchMeta(phase: HttpRequestSpec['phase'] = 'AUTH'): Promise<NodeMeta> {
    const payload = await this.requestJson('GET', '/api/meta', null, { phase });
    if (!payload) {
      throw new HarnessError('节点 meta 响应无效', {
        code: 'invalid_meta',
        source: 'NODE',
        phase,
      });
    }
    return validateNodeMeta(payload);
  }

  /** Create an ordinary node key via POST /api/keys. Raw token is shown once. */
  async createKey(name: string, token?: string | null): Promise<CreatedNodeKey> {
    const body: JsonObject = { name };
    const custom = (token ?? '').trim();
    if (custom) body.token = custom;
    const payload = await this.postJson('/api/keys', body);
    if (!payload) {
      throw new HarnessError('节点返回的创建 API Key 响应无效', {
        code: 'invalid_response',
      });
    }
    const rawToken = strOrNull(payload, 'token');
    const key = payload.key;
    if (!rawToken || !key || typeof key !== 'object' || Array.isArray(key)) {
      throw new HarnessError('节点返回的创建 API Key 响应缺少 token 或 key', {
        code: 'invalid_response',
      });
    }
    const keyObj = key as JsonObject;
    const id = strOrNull(keyObj, 'id');
    const keyName = strOrNull(keyObj, 'name');
    if (!id || !keyName) {
      throw new HarnessError('节点返回的创建 API Key 响应缺少 key.id 或 key.name', {
        code: 'invalid_response',
      });
    }
    return { id, name: keyName, token: rawToken };
  }

  /**
   * Credential-free one-time launch ticket exchange. No Bearer, no relay
   * header, no cookies, no redirects, no retry.
   */
  async postLaunchExchange(
    ticket: string,
    parentOrigin: string,
    httpOrigin: string | null = null,
  ): Promise<ExchangeHttpResult> {
    const path = '/apps/__launch/exchange';
    const headers: Record<string, string> = {
      Accept: 'application/json',
      'Content-Type': 'application/json; charset=utf-8',
    };
    if (httpOrigin) headers.Origin = httpOrigin;
    const bodyText = JSON.stringify({ ticket, parent_origin: parentOrigin });
    let response: HttpResponse;
    try {
      response = await this.transport.request({
        method: 'POST',
        url: `${this.baseUrl}${path}`,
        headers,
        bodyBase64: bytesToBase64(utf8Encode(bodyText)),
        timeoutMs: 15_000,
        followRedirects: false,
        includeSetCookies: true,
        pinnedCertPem: this.pinnedCertPem,
        allowLoopbackHttp: this.allowLoopbackHttp,
        phase: 'BUSINESS',
      });
    } catch (error) {
      throw new HarnessError(
        `应用会话交换失败：${error instanceof Error ? error.message : String(error)}`,
        { code: 'network_error', network: true, source: 'NETWORK' },
      );
    }
    return {
      status: response.status,
      statusText: response.statusText,
      bodyText: response.bodyText,
      setCookies: response.setCookies,
    };
  }

  async fetchAttachmentBytes(
    path: string,
    options: { maxBytes?: number; timeoutMs?: number } = {},
  ): Promise<AttachmentBytes> {
    const maxBytes = options.maxBytes ?? 64 * 1024 * 1024;
    const encoded = encodeURIComponent(path);
    const apiPath = `/api/attachment?path=${encoded}`;
    const headers: Record<string, string> = {
      Accept: '*/*',
      ...(await this.authHeaders('/api/attachment', null)),
    };
    const response = await this.transport.request({
      method: 'GET',
      url: `${this.baseUrl}${apiPath}`,
      headers,
      timeoutMs: options.timeoutMs ?? this.timeoutMs,
      followRedirects: false,
      pinnedCertPem: this.pinnedCertPem,
      allowLoopbackHttp: this.allowLoopbackHttp,
      phase: 'ATTACHMENT',
    });
    if (response.status >= 300 && response.status < 400) {
      throw new HarnessError('附件响应重定向已被拒绝', {
        status: response.status,
        code: 'redirect_blocked',
        phase: 'ATTACHMENT',
      });
    }
    if (response.status < 200 || response.status >= 300) {
      throw errorFromPayload(
        response.status,
        response.statusText,
        response.bodyText,
        parseJsonObject(response.bodyText) ?? undefined,
        'ATTACHMENT',
      );
    }
    const declared = Number(headerValue(response, 'content-length') || '-1');
    if (declared > maxBytes) {
      throw new HarnessError('文件过大，超过预览大小上限', {
        status: response.status,
        code: 'too_large',
        phase: 'ATTACHMENT',
      });
    }
    const bytes = responseBytes(response);
    if (bytes.byteLength > maxBytes) {
      throw new HarnessError('文件过大，超过预览大小上限', {
        status: response.status,
        code: 'too_large',
        phase: 'ATTACHMENT',
      });
    }
    return {
      bytes,
      contentType: headerValue(response, 'content-type') || 'application/octet-stream',
      declaredLength: declared,
      status: response.status,
    };
  }

  async downloadAttachment(
    path: string,
    options: {
      maxBytes?: number;
      fileName?: string;
      timeoutMs?: number;
      requestId?: string;
    } = {},
  ): Promise<DownloadedAttachment> {
    const maxBytes = options.maxBytes ?? 64 * 1024 * 1024;
    const headers: Record<string, string> = {
      Accept: '*/*',
      ...(await this.authHeaders('/api/attachment', null)),
    };
    const requestId = options.requestId ?? `att-${Date.now()}`;
    const result = await this.transport.downloadFile({
      requestId,
      url: `${this.baseUrl}/api/attachment?path=${encodeURIComponent(path)}`,
      headers,
      maxBytes,
      timeoutMs: options.timeoutMs ?? this.timeoutMs,
      pinnedCertPem: this.pinnedCertPem,
      allowLoopbackHttp: this.allowLoopbackHttp,
      fileName: options.fileName,
    });
    if (result.status >= 300 && result.status < 400) {
      throw new HarnessError('附件响应重定向已被拒绝', {
        status: result.status,
        code: 'redirect_blocked',
        phase: 'ATTACHMENT',
      });
    }
    if (result.status < 200 || result.status >= 300) {
      throw errorFromPayload(result.status, result.statusText, result.bodyText, undefined, 'ATTACHMENT');
    }
    if (result.size > maxBytes) {
      throw new HarnessError('文件过大', { code: 'too_large', phase: 'ATTACHMENT' });
    }
    return {
      path: result.path,
      size: result.size,
      contentType: headerValue({ ...result, bodyBase64: null, bodyText: result.bodyText, setCookies: [] } as HttpResponse, 'content-type') || '',
      status: result.status,
    };
  }

  async archiveList(path: string): Promise<ArchiveDirectory> {
    const payload = await this.requestJson(
      'GET',
      `/api/attachment/archive?path=${encodeURIComponent(path.replace(/\\/g, '/'))}`,
      null,
      { phase: 'ATTACHMENT' },
    );
    if (!payload) {
      throw new HarnessError('节点返回无法解析的压缩包列表', {
        code: 'invalid_response',
        phase: 'ATTACHMENT',
      });
    }
    return parseRemoteArchiveList(payload);
  }

  /**
   * One reconnecting SSE subscription per committed node session generation.
   * Backoff 500ms → 10s capped. 401/403 stop retrying and surface status.
   */
  subscribeEvents(options: SubscribeOptions): { cancel: () => void } {
    const backoff = options.backoffMs ?? [500, 1000, 2000, 4000, 8000, 10000];
    let cancelled = false;
    let attempt = 0;
    let everOpened = false;
    let activeCancel: (() => void) | null = null;
    let timer: ReturnType<typeof setTimeout> | null = null;
    let generation = 0;

    const schedule = (delay: number) => {
      if (cancelled) return;
      const myGen = generation;
      timer = setTimeout(() => {
        timer = null;
        if (!cancelled && myGen === generation) void connect();
      }, delay);
    };

    const connect = async () => {
      if (cancelled) return;
      const myGen = ++generation;
      const path = '/api/events';
      let headers: Record<string, string>;
      try {
        headers = {
          Accept: 'text/event-stream',
          ...(await this.authHeaders(path, null)),
        };
      } catch (error) {
        if (cancelled || myGen !== generation) return;
        options.onStatus?.('reconnecting');
        const delay = backoff[Math.min(attempt, backoff.length - 1)];
        attempt += 1;
        schedule(delay);
        return;
      }
      if (cancelled || myGen !== generation) return;
      const parser = new SseParser();
      let opened = false;
      let stoppedForAuth = false;
      let ended = false;
      let connection: { cancel: () => void } | null = null;
      const finishAttempt = (status: 'reconnecting' | 'closed' | 'unauthorized' | 'forbidden') => {
        if (ended || cancelled || myGen !== generation) return;
        ended = true;
        if (connection) {
          connection.cancel();
          connection = null;
        }
        activeCancel = null;
        if (status === 'unauthorized' || status === 'forbidden') {
          options.onStatus?.(status);
          return;
        }
        options.onStatus?.('reconnecting');
        const delay = backoff[Math.min(attempt, backoff.length - 1)];
        attempt += 1;
        schedule(delay);
      };
      connection = this.transport.openSse(
        {
          requestId: `sse-${generation}-${Date.now()}`,
          url: `${this.baseUrl}${path}`,
          headers,
          timeoutMs: 45_000,
          pinnedCertPem: this.pinnedCertPem,
          allowLoopbackHttp: this.allowLoopbackHttp,
        },
        {
          onOpen: () => {
            if (cancelled || ended || myGen !== generation) return;
            opened = true;
            attempt = 0;
            void (async () => {
              try {
                if (everOpened) await options.onReconnected?.();
              } catch {
                // History calibration failure keeps the stream; snapshot/reconnect handles it.
              }
              if (cancelled || ended || myGen !== generation) return;
              if (everOpened) {
                // Reconnected calibration completed; live state may continue.
              }
              everOpened = true;
              options.onStatus?.('open');
            })();
          },
          onChunk: bytes => {
            if (cancelled || myGen !== generation) return;
            for (const frame of parser.push(bytes)) {
              const event = parseChatEventFromFrame(frame);
              if (event) {
                try {
                  void Promise.resolve(options.onEvent(event)).catch(() => undefined);
                } catch {
                  // Event handlers own their error state.
                }
              }
            }
          },
          onHttpError: (status, statusText, bodyText) => {
            if (cancelled || myGen !== generation) return;
            if (status === 401) {
              stoppedForAuth = true;
              finishAttempt('unauthorized');
            } else if (status === 403) {
              stoppedForAuth = true;
              finishAttempt('forbidden');
            } else {
              // Any HTTP failure other than auth retries with backoff.
              void statusText;
              void bodyText;
            }
          },
          onError: error => {
            if (cancelled || myGen !== generation) return;
            if (error.code === 'aborted') return;
            if (error.isNodeAuthRejected) {
              stoppedForAuth = true;
              finishAttempt('unauthorized');
            } else if (error.isNodeForbidden) {
              stoppedForAuth = true;
              finishAttempt('forbidden');
            }
          },
          onClose: () => {
            if (cancelled || myGen !== generation) return;
            if (stoppedForAuth) return;
            if (!opened) {
              // A failed response already went through onHttpError; retry otherwise.
            }
            try {
              const rest = parser.finish();
              for (const frame of rest) {
                const event = parseChatEventFromFrame(frame);
                if (event) {
                  try {
                    void Promise.resolve(options.onEvent(event)).catch(() => undefined);
                  } catch {
                    // ignore
                  }
                }
              }
            } catch {
              // parser flush failure still triggers reconnect
            }
            finishAttempt('reconnecting');
          },
        },
      );
      activeCancel = () => {
        connection?.cancel();
      };
    };

    void connect();
    return {
      cancel: () => {
        cancelled = true;
        generation += 1;
        if (timer) {
          clearTimeout(timer);
          timer = null;
        }
        if (activeCancel) activeCancel();
        activeCancel = null;
      },
    };
  }

  /** Expose the underlying transport for tests and connectivity diagnostics. */
  getTransport(): HttpTransport {
    return this.transport;
  }
}

function parseChatEventFromFrame(frame: { event: string; data: string }): ChatEvent | null {
  if (
    frame.event !== 'message' &&
    frame.event !== '' &&
    frame.event !== 'chat-event'
  ) {
    return null;
  }
  if (!frame.data) return null;
  const obj = parseJsonObject(frame.data);
  if (!obj) return null;
  return parseChatEvent(obj);
}

export function normalizeNodeOrigin(
  raw: string,
  allowLoopbackHttp = false,
): string {
  return parseBaseUrl(raw, {
    allowHttp: allowLoopbackHttp,
    allowPathPrefix: true,
  }).base;
}

export async function verifyNodeTls(
  origin: string,
  options: {
    transport: HttpTransport;
    pinnedCertPem?: string | null;
    allowLoopbackHttp?: boolean;
  },
): Promise<TlsVerifyResult> {
  let parsed: ParsedBaseUrl;
  try {
    parsed = parseBaseUrl(origin, {
      allowHttp: Boolean(options.allowLoopbackHttp),
      allowPathPrefix: true,
    });
  } catch (error) {
    return {
      ok: false,
      certificatePem: null,
      error: error instanceof Error ? error.message : '节点地址无效',
      certificateError: false,
    };
  }
  if (parsed.scheme === 'http') {
    return { ok: true, certificatePem: null, error: null, certificateError: false };
  }
  return options.transport.verifyTls(
    parsed.base,
    options.pinnedCertPem ?? null,
    Boolean(options.allowLoopbackHttp),
  );
}

export async function probeNodeMeta(
  origin: string,
  token: string,
  expectedHarnessId: string | null,
  options: {
    transport: HttpTransport;
    pinnedCertPem?: string | null;
    allowLoopbackHttp?: boolean;
    relayAccess?: RelayAccess | null;
  },
): Promise<NodeMeta> {
  const client = new HarnessClient({
    origin,
    token,
    transport: options.transport,
    pinnedCertPem: options.pinnedCertPem ?? null,
    allowLoopbackHttp: options.allowLoopbackHttp,
    relayAccess: options.relayAccess,
  });
  const meta = await client.fetchMeta('AUTH');
  if (expectedHarnessId && meta.harnessId !== expectedHarnessId) {
    throw new HarnessError('节点身份不匹配：meta 的 harness_id 与所选节点不一致', {
      code: 'identity_mismatch',
      source: 'NODE',
      phase: 'AUTH',
    });
  }
  return meta;
}

export function encodeAttachmentPath(path: string): string {
  return encodeURIComponent(path);
}

export function mediaAttachmentPath(path: string): string {
  return `/api/attachment?path=${encodeURIComponent(path)}`;
}

export { joinUrl, utf8Decode };
