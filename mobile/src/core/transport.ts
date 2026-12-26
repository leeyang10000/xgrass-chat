import { base64ToBytes, bytesToBase64, utf8Decode, utf8Encode } from './bytes';
import { AbortedError, errorFromPayload, HarnessError } from './errors';
import { RequestPhase } from './errors';
import { JsonObject } from './json';

export interface HttpRequestSpec {
  requestId?: string;
  method: string;
  url: string;
  headers?: Record<string, string>;
  bodyText?: string | null;
  bodyBase64?: string | null;
  timeoutMs?: number;
  /** Must always be false for authenticated requests; redirects are rejected. */
  followRedirects?: false;
  includeSetCookies?: boolean;
  pinnedCertPem?: string | null;
  allowLoopbackHttp?: boolean;
  /** Test doubles may inspect this label; never sent on the wire. */
  phase?: RequestPhase;
}

export interface HttpResponse {
  requestId?: string;
  status: number;
  statusText: string;
  headers: Record<string, string>;
  setCookies: string[];
  bodyText: string;
  bodyBase64: string | null;
}

export interface SseRequestSpec {
  requestId: string;
  url: string;
  headers: Record<string, string>;
  timeoutMs?: number;
  pinnedCertPem?: string | null;
  allowLoopbackHttp?: boolean;
}

export interface SseObserver {
  onOpen: (status: number, headers: Record<string, string>) => void;
  onChunk: (bytes: Uint8Array) => void;
  onHttpError: (status: number, statusText: string, bodyText: string) => void;
  onError: (error: HarnessError) => void;
  onClose: () => void;
}

export interface SseConnection {
  cancel: () => void;
}

export interface TlsVerifyResult {
  ok: boolean;
  certificatePem: string | null;
  error: string | null;
  certificateError: boolean;
}

export interface DownloadFileSpec {
  requestId: string;
  url: string;
  headers?: Record<string, string>;
  maxBytes: number;
  timeoutMs?: number;
  pinnedCertPem?: string | null;
  allowLoopbackHttp?: boolean;
  /** Optional cache file name (already sanitized by core). */
  fileName?: string;
}

export interface DownloadFileResult {
  status: number;
  statusText: string;
  headers: Record<string, string>;
  path: string | null;
  size: number;
  bodyText: string;
}

export interface HttpTransport {
  request(spec: HttpRequestSpec): Promise<HttpResponse>;
  openSse(spec: SseRequestSpec, observer: SseObserver): SseConnection;
  verifyTls(
    origin: string,
    pinnedCertPem: string | null,
    allowLoopbackHttp: boolean,
  ): Promise<TlsVerifyResult>;
  downloadFile(spec: DownloadFileSpec): Promise<DownloadFileResult>;
}

/** Serialize an error response body into the same HarnessError shape as nodes. */
export function httpResponseToError(
  response: HttpResponse,
  phase: HttpRequestSpec['phase'] = 'BUSINESS',
): HarnessError {
  return errorFromPayload(
    response.status,
    response.statusText,
    response.bodyText,
    undefined,
    phase === 'SSE'
      ? 'SSE'
      : phase === 'ATTACHMENT'
        ? 'ATTACHMENT'
        : phase === 'AUTH'
          ? 'AUTH'
          : phase === 'TLS'
            ? 'TLS'
            : 'BUSINESS',
  );
}

export function base64BodyToJson(bodyBase64: string | null): JsonObject | null {
  if (!bodyBase64) return null;
  const text = utf8Decode(base64ToBytes(bodyBase64));
  try {
    const parsed = JSON.parse(text);
    return parsed && typeof parsed === 'object' && !Array.isArray(parsed)
      ? (parsed as JsonObject)
      : null;
  } catch {
    return null;
  }
}

/** Minimal fetch transport used only when the native bridge is absent (tests/preview). */
export class FetchTransport implements HttpTransport {
  async request(spec: HttpRequestSpec): Promise<HttpResponse> {
    const controller = new AbortController();
    let timeout: ReturnType<typeof setTimeout> | null = null;
    if (spec.timeoutMs) {
      timeout = setTimeout(() => controller.abort(), spec.timeoutMs);
    }
    try {
      const body = spec.bodyBase64
        ? base64ToBytes(spec.bodyBase64)
        : spec.bodyText ?? undefined;
      const init: RequestInit = {
        method: spec.method,
        headers: spec.headers,
        body: body as never,
        signal: controller.signal,
      };
      (init as Record<string, unknown>).redirect = 'manual';
      const response = (await fetch(spec.url, init)) as unknown as {
        status: number;
        statusText: string;
        arrayBuffer: () => Promise<ArrayBuffer>;
        headers: {
          forEach?: (cb: (value: string, key: string) => void) => void;
          getSetCookie?: () => string[];
          raw?: () => Record<string, string[]>;
        };
      };
      const buffer = await response.arrayBuffer();
      const bytes = new Uint8Array(buffer);
      const bodyText = utf8Decode(bytes);
      const headers: Record<string, string> = {};
      const setCookies: string[] = [];
      const rawHeaders = response.headers;
      if (rawHeaders.getSetCookie) {
        setCookies.push(...rawHeaders.getSetCookie());
      } else if (rawHeaders.forEach) {
        rawHeaders.forEach((value, key) => {
          if (key.toLowerCase() === 'set-cookie') setCookies.push(value);
          else headers[key.toLowerCase()] = value;
        });
      }
      if (typeof rawHeaders.raw === 'function') {
        for (const [key, values] of Object.entries(rawHeaders.raw())) {
          if (key.toLowerCase() === 'set-cookie') {
            for (const value of values) if (!setCookies.includes(value)) setCookies.push(value);
          } else {
            headers[key.toLowerCase()] = values.join(', ');
          }
        }
      }
      return {
        status: response.status,
        statusText: response.statusText,
        headers,
        setCookies,
        bodyText,
        bodyBase64: bytesToBase64(bytes),
      };
    } catch (error) {
      if (controller.signal.aborted) throw new AbortedError();
      throw new HarnessError(
        `无法连接到服务：${error instanceof Error ? error.message : String(error)}`,
        { code: 'network_error', network: true, source: 'NETWORK' },
      );
    } finally {
      if (timeout) clearTimeout(timeout);
    }
  }

  openSse(spec: SseRequestSpec, observer: SseObserver): SseConnection {
    const controller = new AbortController();
    let cancelled = false;
    const run = async () => {
      try {
        const init: RequestInit = {
          method: 'GET',
          headers: { ...spec.headers, Accept: 'text/event-stream' },
          signal: controller.signal,
        };
        (init as Record<string, unknown>).redirect = 'manual';
        const response = (await fetch(spec.url, init)) as unknown as {
          status: number;
          statusText: string;
          text: () => Promise<string>;
          body: unknown;
        };
        if (cancelled) return;
        if (response.status !== 200) {
          const text = await response.text();
          observer.onHttpError(response.status, response.statusText, text);
          observer.onClose();
          return;
        }
        observer.onOpen(response.status, {});
        const body = response.body as {
          getReader?: () => {
            read: () => Promise<{ value?: Uint8Array; done: boolean }>;
            cancel: () => Promise<void>;
          };
        } | null;
        if (!body?.getReader) {
          observer.onError(
            new HarnessError('当前运行环境不支持流式读取', {
              code: 'stream_unsupported',
              source: 'CLIENT',
            }),
          );
          observer.onClose();
          return;
        }
        const reader = body.getReader();
        while (!cancelled) {
          const { value, done } = await reader.read();
          if (done) break;
          if (value) observer.onChunk(value);
        }
        if (!cancelled) observer.onClose();
      } catch (error) {
        if (cancelled || controller.signal.aborted) return;
        observer.onError(
          new HarnessError(
            error instanceof Error ? error.message : 'stream network error',
            { code: 'network_error', network: true, source: 'NETWORK', phase: 'SSE' },
          ),
        );
        observer.onClose();
      }
    };
    void run();
    return {
      cancel: () => {
        cancelled = true;
        controller.abort();
      },
    };
  }

  async verifyTls(
    _origin: string,
    _pinnedCertPem: string | null,
    _allowLoopbackHttp: boolean,
  ): Promise<TlsVerifyResult> {
    return {
      ok: false,
      certificatePem: null,
      error: 'TLS 验证需要原生能力',
      certificateError: true,
    };
  }

  async downloadFile(spec: DownloadFileSpec): Promise<DownloadFileResult> {
    const response = await this.request({
      ...spec,
      method: 'GET',
      timeoutMs: spec.timeoutMs ?? 30000,
      phase: 'ATTACHMENT',
    });
    return {
      status: response.status,
      statusText: response.statusText,
      headers: response.headers,
      path: null,
      size: utf8Encode(response.bodyText).length,
      bodyText: response.bodyText,
    };
  }
}
