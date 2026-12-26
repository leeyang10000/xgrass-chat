import { NativeEventEmitter, NativeModules, Platform } from 'react-native';
import { base64ToBytes, utf8Decode, utf8Encode } from '../core/bytes';
import { AbortedError, HarnessError } from '../core/errors';
import { JsonObject, bool, str, strOrNull } from '../core/json';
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
} from '../core/transport';
import {
  PlatformCapabilities,
  AppSummary,
} from '../core/models';

type NativeNativeModule = {
  getBuildInfo?: () => Promise<Record<string, unknown>>;
  httpRequest?: (requestJson: string) => Promise<Record<string, unknown>>;
  cancelHttp?: (requestId: string) => void;
  openSse?: (optionsJson: string) => void;
  cancelSse?: (requestId: string) => void;
  verifyTls?: (origin: string, pinnedCertPem: string | null, allowLoopbackHttp: boolean) => Promise<Record<string, unknown>>;
  downloadFile?: (optionsJson: string) => Promise<Record<string, unknown>>;
  readFileBase64?: (uri: string, maxBytes: number) => Promise<string>;
  writeCacheFile?: (name: string, base64: string) => Promise<string>;
  clearPreviewCache?: () => Promise<void>;
  shareFile?: (path: string, mime: string, title: string) => Promise<void>;
  shareText?: (text: string, title: string) => Promise<void>;
  copyToClipboard?: (text: string) => Promise<void>;
  pickFile?: () => Promise<Record<string, unknown>>;
  getNotificationPermission?: () => Promise<string>;
  requestNotificationPermission?: () => Promise<string>;
  openNotificationSettings?: () => Promise<void>;
  showLocalNotification?: (payloadJson: string) => Promise<void>;
  cancelLocalNotification?: (id: string) => Promise<void>;
  startForegroundConnection?: (title: string, body: string) => Promise<void>;
  stopForegroundConnection?: () => Promise<void>;
  setRemotePushToken?: (token: string | null) => Promise<void>;
  startDiscovery?: () => Promise<void>;
  stopDiscovery?: () => Promise<void>;
  startVoice?: () => Promise<void>;
  stopVoice?: () => Promise<void>;
  pdfPageCount?: (path: string) => Promise<number>;
  pdfPageInfo?: (path: string) => Promise<Record<string, unknown>>;
  pdfRenderPage?: (path: string, pageIndex: number, width: number) => Promise<string>;
  getAppOpenUrl?: (appKey: string) => Promise<string | null>;
  clearWebViewData?: () => Promise<void>;
  setWebViewCookies?: (url: string, cookiesJson: string) => Promise<void>;
  getPendingNotificationTap?: () => Promise<Record<string, unknown> | null>;
};

const nativeModule: NativeNativeModule | undefined =
  (NativeModules as Record<string, NativeNativeModule | undefined>).XgrassNative;

let emitter: NativeEventEmitter | null = null;
try {
  emitter = nativeModule ? new NativeEventEmitter(nativeModule as never) : null;
} catch {
  emitter = null;
}

export function hasNativeBridge(): boolean {
  return Boolean(nativeModule?.httpRequest && nativeModule?.openSse);
}

export function nativeModuleOrNull(): NativeNativeModule | null {
  return nativeModule ?? null;
}

export function subscribeNativeEvent(
  name: string,
  listener: (payload: JsonObject) => void,
): () => void {
  if (!emitter) return () => undefined;
  const subscription = emitter.addListener(name, (payload: unknown) => {
    if (payload && typeof payload === 'object') {
      listener(payload as JsonObject);
    }
  });
  return () => subscription.remove();
}

function parseHeaders(value: unknown): Record<string, string> {
  if (!value || typeof value !== 'object') return {};
  const out: Record<string, string> = {};
  for (const [key, item] of Object.entries(value as Record<string, unknown>)) {
    if (typeof item === 'string') out[key.toLowerCase()] = item;
    else if (Array.isArray(item)) out[key.toLowerCase()] = item.join(', ');
  }
  return out;
}

function parseSetCookies(value: unknown): string[] {
  if (!Array.isArray(value)) return [];
  return value.filter((item): item is string => typeof item === 'string');
}

function networkError(error: unknown, phase: HttpRequestSpec['phase']): HarnessError {
  const message = error instanceof Error ? error.message : String(error);
  if (/abort|cancel/i.test(message)) return new HarnessError('已取消', { code: 'aborted', aborted: true });
  return new HarnessError(`无法连接到服务：${message}`, {
    code: 'network_error',
    network: true,
    source: 'NETWORK',
    phase: phase === 'SSE' ? 'SSE' : phase === 'ATTACHMENT' ? 'ATTACHMENT' : 'BUSINESS',
  });
}

/** Native OkHttp / URLSession transport with per-node TLS pinning and SSE. */
export class NativeTransport implements HttpTransport {
  private nextId = 1;

  private id(prefix: string): string {
    this.nextId += 1;
    return `${prefix}-${Date.now()}-${this.nextId}`;
  }

  async request(spec: HttpRequestSpec): Promise<HttpResponse> {
    if (!nativeModule?.httpRequest) {
      throw new HarnessError('原生网络模块不可用', { code: 'native_unavailable', source: 'CLIENT' });
    }
    const requestId = spec.requestId ?? this.id('req');
    const payload = {
      requestId,
      method: spec.method,
      url: spec.url,
      headers: spec.headers ?? {},
      bodyBase64: spec.bodyBase64 ?? (spec.bodyText != null ? encodeBase64FromText(spec.bodyText) : null),
      timeoutMs: spec.timeoutMs ?? 30000,
      followRedirects: false,
      includeSetCookies: Boolean(spec.includeSetCookies),
      pinnedCertPem: spec.pinnedCertPem ?? null,
      allowLoopbackHttp: Boolean(spec.allowLoopbackHttp),
    };
    let raw: Record<string, unknown>;
    try {
      raw = await nativeModule.httpRequest(JSON.stringify(payload));
    } catch (error) {
      throw networkError(error, spec.phase);
    }
    const status = typeof raw.status === 'number' ? raw.status : 0;
    const bodyBase64 = typeof raw.bodyBase64 === 'string' ? raw.bodyBase64 : null;
    return {
      requestId,
      status,
      statusText: str(raw, 'statusText'),
      headers: parseHeaders(raw.headers),
      setCookies: parseSetCookies(raw.setCookies),
      bodyText: bodyBase64 ? utf8Decode(base64ToBytes(bodyBase64)) : str(raw, 'bodyText'),
      bodyBase64,
    };
  }

  openSse(spec: SseRequestSpec, observer: SseObserver): SseConnection {
    if (!nativeModule?.openSse) {
      observer.onError(
        new HarnessError('原生事件流模块不可用', { code: 'native_unavailable', source: 'CLIENT', phase: 'SSE' }),
      );
      observer.onClose();
      return { cancel: () => undefined };
    }
    let closed = false;
    const unsubscribe = subscribeNativeEvent('XgrassSse', event => {
      if (str(event, 'requestId') !== spec.requestId) return;
      const type = str(event, 'type');
      if (type === 'open') {
        observer.onOpen(200, parseHeaders(event.headers));
      } else if (type === 'chunk') {
        const base64 = strOrNull(event, 'base64');
        if (base64) observer.onChunk(base64ToBytes(base64));
      } else if (type === 'httpError') {
        observer.onHttpError(
          typeof event.status === 'number' ? event.status : 0,
          str(event, 'statusText'),
          str(event, 'bodyText'),
        );
      } else if (type === 'error') {
        const network = bool(event, 'network');
        const certificate = bool(event, 'certificate');
        observer.onError(
          new HarnessError(str(event, 'message', 'stream error'), {
            code: str(event, 'code', network ? 'network_error' : 'stream_error'),
            network,
            certificate,
            certificatePem: strOrNull(event, 'certificatePem'),
            source: certificate ? 'TLS' : network ? 'NETWORK' : 'NODE',
            phase: 'SSE',
          }),
        );
      } else if (type === 'close') {
        if (!closed) {
          closed = true;
          unsubscribe();
          observer.onClose();
        }
      }
    });
    try {
      nativeModule.openSse(
        JSON.stringify({
          requestId: spec.requestId,
          url: spec.url,
          headers: spec.headers,
          timeoutMs: spec.timeoutMs ?? 45000,
          pinnedCertPem: spec.pinnedCertPem ?? null,
          allowLoopbackHttp: Boolean(spec.allowLoopbackHttp),
        }),
      );
    } catch (error) {
      closed = true;
      unsubscribe();
      observer.onError(networkError(error, 'SSE'));
      observer.onClose();
    }
    return {
      cancel: () => {
        if (closed) return;
        closed = true;
        unsubscribe();
        nativeModule.cancelSse?.(spec.requestId);
      },
    };
  }

  async verifyTls(
    origin: string,
    pinnedCertPem: string | null,
    allowLoopbackHttp: boolean,
  ): Promise<TlsVerifyResult> {
    if (!nativeModule?.verifyTls) {
      return {
        ok: false,
        certificatePem: null,
        error: 'TLS 验证需要原生能力',
        certificateError: true,
      };
    }
    try {
      const raw = await nativeModule.verifyTls(origin, pinnedCertPem, allowLoopbackHttp);
      return {
        ok: bool(raw, 'ok'),
        certificatePem: strOrNull(raw, 'certificatePem'),
        error: strOrNull(raw, 'error'),
        certificateError: bool(raw, 'certificateError'),
      };
    } catch (error) {
      return {
        ok: false,
        certificatePem: null,
        error: error instanceof Error ? error.message : String(error),
        certificateError: false,
      };
    }
  }

  async downloadFile(spec: DownloadFileSpec): Promise<DownloadFileResult> {
    if (!nativeModule?.downloadFile) {
      throw new HarnessError('原生文件下载模块不可用', { code: 'native_unavailable', source: 'CLIENT' });
    }
    let raw: Record<string, unknown>;
    try {
      raw = await nativeModule.downloadFile(
        JSON.stringify({
          requestId: spec.requestId,
          url: spec.url,
          headers: spec.headers ?? {},
          maxBytes: spec.maxBytes,
          timeoutMs: spec.timeoutMs ?? 45000,
          pinnedCertPem: spec.pinnedCertPem ?? null,
          allowLoopbackHttp: Boolean(spec.allowLoopbackHttp),
          fileName: spec.fileName ?? null,
        }),
      );
    } catch (error) {
      throw networkError(error, 'ATTACHMENT');
    }
    return {
      status: typeof raw.status === 'number' ? raw.status : 0,
      statusText: str(raw, 'statusText'),
      headers: parseHeaders(raw.headers),
      path: strOrNull(raw, 'path'),
      size: typeof raw.size === 'number' ? raw.size : 0,
      bodyText: str(raw, 'bodyText'),
    };
  }
}

function encodeBase64FromText(text: string): string {
  // Local import avoids a cycle with bytes.ts helpers.
  const { bytesToBase64 } = require('../core/bytes') as typeof import('../core/bytes');
  return bytesToBase64(utf8Encode(text));
}

export async function readPlatformBuildInfo(): Promise<PlatformCapabilities> {
  let raw: Record<string, unknown> = {};
  try {
    raw = (await nativeModule?.getBuildInfo?.()) ?? {};
  } catch {
    raw = {};
  }
  const platform = Platform.OS === 'ios' ? 'ios' : 'android';
  const appId =
    str(raw, 'applicationId') ||
    (platform === 'ios' ? 'top.xgrass.chat' : 'top.xgrass.chat');
  const buildType =
    str(raw, 'buildType') === 'release' ? 'release' : __DEV__ ? 'debug' : 'release';
  const serverUrl =
    str(raw, 'serverUrl') ||
    (buildType === 'release'
      ? 'https://chat-server.example.com'
      : 'http://127.0.0.1:3100');
  const pushToken = strOrNull(raw, 'pushToken');
  return {
    platform,
    appVersion: str(raw, 'versionName') || str(raw, 'appVersion') || '0.1.0',
    buildNumber: str(raw, 'versionCode') || str(raw, 'buildNumber') || '1',
    buildType,
    applicationId: appId,
    serverUrl,
    relayWebOrigin: str(raw, 'relayWebOrigin') || 'https://chat.example.com',
    hasNativeTransport: hasNativeBridge(),
    hasLanDiscovery: Boolean(nativeModule?.startDiscovery),
    hasNotifications: Boolean(nativeModule?.showLocalNotification),
    hasVoice: typeof raw.hasVoice === 'boolean' ? raw.hasVoice : Boolean(nativeModule?.startVoice),
    hasRemotePush: Boolean(raw.hasRemotePush),
    hasPdfRenderer: Boolean(nativeModule?.pdfRenderPage),
    deviceId: str(raw, 'deviceId'),
    pushProvider: pushToken ? 'fcm' : 'none',
    pushToken,
  };
}

export async function platformReadFileBase64(uri: string, maxBytes: number): Promise<Uint8Array> {
  if (!nativeModule?.readFileBase64) {
    throw new HarnessError('原生文件读取模块不可用', { code: 'native_unavailable', source: 'CLIENT' });
  }
  const base64 = await nativeModule.readFileBase64(uri, maxBytes);
  return base64ToBytes(base64);
}

export async function platformWriteCacheFile(name: string, bytes: Uint8Array): Promise<string> {
  if (!nativeModule?.writeCacheFile) {
    throw new HarnessError('原生缓存模块不可用', { code: 'native_unavailable', source: 'CLIENT' });
  }
  const { bytesToBase64 } = await import('../core/bytes');
  return nativeModule.writeCacheFile(name, bytesToBase64(bytes));
}

export async function platformClearPreviewCache(): Promise<void> {
  await nativeModule?.clearPreviewCache?.();
}

export async function platformCopyText(text: string): Promise<void> {
  if (nativeModule?.copyToClipboard) {
    await nativeModule.copyToClipboard(text);
    return;
  }
  const rn = require('react-native') as { Clipboard?: { setString?: (value: string) => void } };
  if (rn.Clipboard?.setString) {
    rn.Clipboard.setString(text);
    return;
  }
  throw new HarnessError('剪贴板不可用', { code: 'clipboard_unavailable', source: 'CLIENT' });
}

export async function platformShareFile(path: string, mime: string, title: string): Promise<void> {
  if (nativeModule?.shareFile) {
    await nativeModule.shareFile(path, mime, title);
    return;
  }
  throw new HarnessError('原生分享模块不可用', { code: 'native_unavailable', source: 'CLIENT' });
}

export async function platformShareText(text: string, title: string): Promise<void> {
  if (nativeModule?.shareText) {
    await nativeModule.shareText(text, title);
    return;
  }
  const { Share } = require('react-native') as typeof import('react-native');
  await Share.share({ message: text, title });
}

export async function platformPickFile(): Promise<{
  name: string;
  uri: string;
  mime: string | null;
  size: number | null;
} | null> {
  if (nativeModule?.pickFile) {
    const raw = await nativeModule.pickFile();
    if (!raw || bool(raw, 'cancelled')) return null;
    return {
      name: str(raw, 'name', 'file'),
      uri: str(raw, 'uri'),
      mime: strOrNull(raw, 'mime'),
      size: typeof raw.size === 'number' ? raw.size : typeof raw.size === 'string' ? Number(raw.size) : null,
    };
  }
  const picker = require('@react-native-documents/picker') as {
    pick?: (options: object) => Promise<Array<{ name?: string; uri?: string; type?: string; size?: number }>>;
  };
  if (!picker.pick) throw new HarnessError('文件选择器不可用', { code: 'native_unavailable', source: 'CLIENT' });
  try {
    const result = await picker.pick({ type: ['*/*'], allowMultiSelection: false, mode: 'import' });
    const file = result[0];
    if (!file?.uri) return null;
    return {
      name: file.name ?? 'file',
      uri: file.uri,
      mime: file.type ?? null,
      size: typeof file.size === 'number' ? file.size : null,
    };
  } catch (error) {
    const message = error instanceof Error ? error.message : String(error);
    if (/cancel|dismiss|user cancelled/i.test(message)) return null;
    throw error;
  }
}

export function platformReady(): boolean {
  return Boolean(nativeModule);
}

export function platformName(): 'android' | 'ios' {
  return Platform.OS === 'ios' ? 'ios' : 'android';
}

