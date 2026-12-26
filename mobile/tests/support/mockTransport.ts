import {
  DownloadFileResult,
  DownloadFileSpec,
  HttpRequestSpec,
  HttpResponse,
  HttpTransport,
  SseConnection,
  SseObserver,
  SseRequestSpec,
  TlsVerifyResult,
} from '../../src/core/transport';
import { utf8Encode } from '../../src/core/bytes';

export function jsonResponse(
  status: number,
  body: unknown,
  options: { headers?: Record<string, string>; setCookies?: string[] } = {},
): HttpResponse {
  const text = typeof body === 'string' ? body : JSON.stringify(body);
  const headers: Record<string, string> = {
    'content-type': 'application/json',
    ...(options.headers ?? {}),
  };
  return {
    status,
    statusText: status >= 200 && status < 300 ? 'OK' : 'Error',
    headers,
    setCookies: options.setCookies ?? [],
    bodyText: text,
    bodyBase64: null,
  };
}

export type RequestHandler = (spec: HttpRequestSpec) => Promise<HttpResponse> | HttpResponse;
export type SseHandler = (
  spec: SseRequestSpec,
  observer: SseObserver,
  connection: SseConnection,
) => void | Promise<void>;
export type TlsHandler = (
  origin: string,
  pinnedCertPem: string | null,
  allowLoopbackHttp: boolean,
) => Promise<TlsVerifyResult> | TlsVerifyResult;
export type DownloadHandler = (spec: DownloadFileSpec) => Promise<DownloadFileResult> | DownloadFileResult;

export class MockTransport implements HttpTransport {
  requests: HttpRequestSpec[] = [];
  sseRequests: SseRequestSpec[] = [];
  downloadRequests: DownloadFileSpec[] = [];
  private handler: RequestHandler;
  private sseHandler: SseHandler;
  private tlsHandler: TlsHandler;
  private downloadHandler: DownloadHandler;
  activeSse: Array<{ spec: SseRequestSpec; observer: SseObserver; cancelled: boolean }> = [];

  constructor(options: {
    handler?: RequestHandler;
    sse?: SseHandler;
    tls?: TlsHandler;
    download?: DownloadHandler;
  } = {}) {
    this.handler =
      options.handler ??
      (() => jsonResponse(200, {}));
    this.sseHandler = options.sse ?? (() => undefined);
    this.tlsHandler =
      options.tls ??
      (() => ({ ok: true, certificatePem: '-----BEGIN CERTIFICATE-----\nAAAA\n-----END CERTIFICATE-----\n', error: null, certificateError: false }));
    this.downloadHandler =
      options.download ??
      (spec => ({
        status: 200,
        statusText: 'OK',
        headers: { 'content-type': 'application/octet-stream' },
        path: `cache://${spec.fileName ?? 'file'}`,
        size: 3,
        bodyText: '',
      }));
  }

  setHandler(handler: RequestHandler) {
    this.handler = handler;
  }

  setSse(sse: SseHandler) {
    this.sseHandler = sse;
  }

  setTls(tls: TlsHandler) {
    this.tlsHandler = tls;
  }

  setDownload(download: DownloadHandler) {
    this.downloadHandler = download;
  }

  async request(spec: HttpRequestSpec): Promise<HttpResponse> {
    this.requests.push(spec);
    return this.handler(spec);
  }

  openSse(spec: SseRequestSpec, observer: SseObserver): SseConnection {
    this.sseRequests.push(spec);
    const entry = { spec, observer, cancelled: false };
    this.activeSse.push(entry);
    const connection: SseConnection = {
      cancel: () => {
        entry.cancelled = true;
      },
    };
    Promise.resolve(this.sseHandler(spec, observer, connection)).catch(() => undefined);
    return connection;
  }

  async verifyTls(
    origin: string,
    pinnedCertPem: string | null,
    allowLoopbackHttp: boolean,
  ): Promise<TlsVerifyResult> {
    return this.tlsHandler(origin, pinnedCertPem, allowLoopbackHttp);
  }

  async downloadFile(spec: DownloadFileSpec): Promise<DownloadFileResult> {
    this.downloadRequests.push(spec);
    return this.downloadHandler(spec);
  }
}

export function sseBytes(text: string): Uint8Array {
  return utf8Encode(text);
}

export const TEST_CERT_PEM = `-----BEGIN CERTIFICATE-----
MIIBszCCAVugAwIBAgIUfakecertificatefortestonly0123456789
-----END CERTIFICATE-----
`;
