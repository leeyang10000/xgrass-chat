import { bytesToBase64, utf8Decode, utf8Encode } from './bytes';
import { isLoopbackHost, parseBaseUrl } from './url';

export const RELEASE_SERVER_URL = 'https://chat-server.example.com';
export const DEV_DEFAULT_SERVER_URL = 'http://127.0.0.1:3100';
export const DEFAULT_RELAY_WEB_ORIGIN = 'https://chat.example.com';

export interface ServerUrlPolicy {
  isRelease: boolean;
  storedPref?: string | null;
  releaseUrl?: string;
  devDefaultUrl?: string;
}

export function serverAllowsHttp(url: string, isRelease: boolean): boolean {
  if (isRelease) return false;
  try {
    const parsed = parseBaseUrl(url, { allowHttp: true });
    return parsed.scheme === 'http' && isLoopbackHost(parsed.host);
  } catch {
    return false;
  }
}

export function normalizeServerUrl(
  raw: string | undefined | null,
  options: { allowHttp?: boolean } = {},
): string {
  const trimmed = (raw ?? '').trim().replace(/\/+$/, '');
  if (!trimmed) throw new Error('Server 地址无效');
  try {
    return parseBaseUrl(trimmed, { allowHttp: Boolean(options.allowHttp) }).origin;
  } catch (error) {
    const message = error instanceof Error ? error.message : '';
    if (message === 'insecure_origin') {
      throw new Error('Server 地址只支持 https（Debug 本机调试地址可用 HTTP）');
    }
    if (message === 'invalid_credentials_in_url') {
      throw new Error('Server 地址不能包含用户名或密码');
    }
    if (message === 'invalid_url_query_or_fragment') {
      throw new Error('Server 地址不能包含查询参数或片段');
    }
    if (message === 'invalid_url_path') {
      throw new Error('Server 地址只能填写协议、主机和端口');
    }
    throw new Error('Server 地址无效');
  }
}

export function resolveServerUrl(policy: ServerUrlPolicy): string {
  if (policy.isRelease) return policy.releaseUrl ?? RELEASE_SERVER_URL;
  const fallback = policy.devDefaultUrl ?? DEV_DEFAULT_SERVER_URL;
  const raw = (policy.storedPref ?? '').trim();
  if (!raw) return fallback;
  try {
    return normalizeServerUrl(raw, { allowHttp: true });
  } catch {
    return fallback;
  }
}

export function encodeBase64Utf8(text: string): string {
  return bytesToBase64(utf8Encode(text));
}

export function decodeBase64Utf8(value: string): string {
  const { base64ToBytes } = require('./bytes') as typeof import('./bytes');
  return utf8Decode(base64ToBytes(value));
}
