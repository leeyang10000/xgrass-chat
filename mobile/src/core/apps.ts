import { HarnessError } from './errors';
import {
  AppDiagnostic,
  AppListPayload,
  AppOpenRecord,
  appOpenFromJson,
  AppSummary,
  appSummaryFromJson,
} from './models';
import { JsonObject, parseJsonObject, str, strOrNull } from './json';
import { NodeSession } from './session';
import { parseBaseUrl } from './url';

export class AppFailure extends Error {
  code: string;
  status: number | null;
  retryable: boolean;
  constructor(message: string, code: string, status: number | null = null, retryable = false) {
    super(message);
    this.name = 'AppFailure';
    this.code = code;
    this.status = status;
    this.retryable = retryable;
  }
}

export interface AppKeyInfo {
  channel: 'release' | 'dev';
  id: string;
  taskId: number | null;
  pathSegments: string[];
  pathPrefix: string;
}

function validAppId(id: string): boolean {
  if (!id || id.length > 64) return false;
  if (!/^[a-z0-9][a-z0-9_-]*$/.test(id)) return false;
  return true;
}

export const AppKeys = {
  parse(raw: string): AppKeyInfo | null {
    if (!raw || raw.length > 160) return null;
    if (raw.startsWith('release:')) {
      const id = raw.slice('release:'.length);
      if (!validAppId(id)) return null;
      return {
        channel: 'release',
        id,
        taskId: null,
        pathSegments: ['apps', 'release', id],
        pathPrefix: `/apps/release/${id}`,
      };
    }
    if (raw.startsWith('dev:')) {
      const rest = raw.slice('dev:'.length);
      const colon = rest.indexOf(':');
      if (colon <= 0) return null;
      const taskRaw = rest.slice(0, colon);
      const id = rest.slice(colon + 1);
      if (!/^\d+$/.test(taskRaw) || !validAppId(id)) return null;
      const taskId = Number(taskRaw);
      if (!Number.isSafeInteger(taskId) || taskId <= 0) return null;
      return {
        channel: 'dev',
        id,
        taskId,
        pathSegments: ['apps', 'dev', String(taskId), id],
        pathPrefix: `/apps/dev/${taskId}/${id}`,
      };
    }
    return null;
  },
};

function validateSegmentEncoding(segment: string) {
  let i = 0;
  while (i < segment.length) {
    if (segment[i] === '%') {
      if (i + 2 >= segment.length) throw new AppFailure('应用路径编码无效', 'invalid_app_url');
      const hi = Number.parseInt(segment[i + 1], 16);
      const lo = Number.parseInt(segment[i + 2], 16);
      if (!Number.isFinite(hi) || !Number.isFinite(lo) || !/^[0-9a-f]/i.test(segment[i + 1]) || !/^[0-9a-f]/i.test(segment[i + 2])) {
        throw new AppFailure('应用路径编码无效', 'invalid_app_url');
      }
      const decoded = (hi << 4) | lo;
      const ambiguous =
        decoded <= 0x20 ||
        decoded === 0x7f ||
        decoded === 0x2f ||
        decoded === 0x5c ||
        decoded === 0x2e ||
        decoded === 0x3f ||
        decoded === 0x23;
      if (ambiguous) {
        throw new AppFailure('应用路径包含编码分隔符', 'invalid_app_url');
      }
      i += 3;
    } else {
      i += 1;
    }
  }
}

function splitAppUrl(rawUrl: string): { path: string; query: string | null; fragment: string | null } {
  const hashIndex = rawUrl.indexOf('#');
  const beforeHash = hashIndex >= 0 ? rawUrl.slice(0, hashIndex) : rawUrl;
  const fragment = hashIndex >= 0 ? rawUrl.slice(hashIndex + 1) : null;
  const queryIndex = beforeHash.indexOf('?');
  const path = queryIndex >= 0 ? beforeHash.slice(0, queryIndex) : beforeHash;
  const query = queryIndex >= 0 ? beforeHash.slice(queryIndex + 1) : null;
  return { path, query, fragment };
}

export const AppUrlPolicy = {
  LAUNCH_PATH: '/apps/__launch',

  validateEntryUrl(rawUrl: string, appKey: string): { relativeUrl: string; pathPrefix: string; pathSegments: string[] } {
    const key = AppKeys.parse(appKey);
    if (!key) throw new AppFailure('应用标识无效', 'invalid_app_key');
    if (!rawUrl || rawUrl.length > 8192) {
      throw new AppFailure('应用地址无效', 'invalid_app_url');
    }
    if (!rawUrl.startsWith('/') || rawUrl.startsWith('//')) {
      throw new AppFailure('应用地址必须是本站相对路径', 'invalid_app_url');
    }
    for (let i = 0; i < rawUrl.length; i++) {
      const code = rawUrl.charCodeAt(i);
      if (code <= 0x20 || code === 0x7f || rawUrl[i] === '\\') {
        throw new AppFailure('应用地址包含非法字符', 'invalid_app_url');
      }
    }
    const { path, query, fragment } = splitAppUrl(rawUrl);
    if (!path.startsWith('/') || path.startsWith('//') || path.includes('//')) {
      throw new AppFailure('应用路径不合法', 'invalid_app_url');
    }
    if (path.includes('\\') || path.includes('#')) {
      throw new AppFailure('应用路径不合法', 'invalid_app_url');
    }
    const segments = path.slice(1).split('/');
    if (segments.some(segment => !segment)) {
      throw new AppFailure('应用路径不合法', 'invalid_app_url');
    }
    for (const segment of segments) {
      if (segment === '.' || segment === '..') {
        throw new AppFailure('应用路径不合法', 'invalid_app_url');
      }
      validateSegmentEncoding(segment);
    }
    const expected = key.pathSegments;
    if (segments.length <= expected.length) {
      throw new AppFailure('应用地址不属于该应用', 'invalid_app_url');
    }
    for (let i = 0; i < expected.length; i++) {
      if (segments[i] !== expected[i]) {
        throw new AppFailure('应用地址不属于该应用', 'invalid_app_url');
      }
    }
    // Verify normalized path from URL-like parsing did not change segments.
    const normalizedSegments = segments.filter(Boolean);
    if (normalizedSegments.length !== segments.length) {
      throw new AppFailure('应用路径不一致', 'invalid_app_url');
    }
    if (query != null && query.includes('#')) {
      throw new AppFailure('应用查询参数无效', 'invalid_app_url');
    }
    void fragment;
    return { relativeUrl: rawUrl, pathPrefix: key.pathPrefix, pathSegments: segments };
  },

  validateLaunchUrl(raw: string | null | undefined): string | null {
    if (raw == null || raw === '') return null;
    if (raw !== AppUrlPolicy.LAUNCH_PATH) {
      throw new AppFailure('启动页地址无效', 'invalid_launch_url');
    }
    return raw;
  },

  isAllowedAbsoluteUrl(rawUrl: string, expectedOrigin: string, pathPrefix: string): boolean {
    let expected: ReturnType<typeof parseBaseUrl>;
    let url: ReturnType<typeof parseBaseUrl>;
    const rawWithoutQuery = rawUrl.split('#')[0].split('?')[0];
    try {
      expected = parseBaseUrl(expectedOrigin, { allowHttp: true, allowPathPrefix: true });
      url = parseBaseUrl(rawWithoutQuery, { allowHttp: true, allowPathPrefix: true });
    } catch {
      return false;
    }
    if (url.scheme !== expected.scheme || url.hostLower !== expected.hostLower || url.port !== expected.port) {
      return false;
    }
    const basePath = expected.pathPrefix;
    const fullPrefix = `${basePath}${pathPrefix}`;
    if (url.pathPrefix === fullPrefix) return false;
    if (!url.pathPrefix.startsWith(`${fullPrefix}/`)) return false;
    const rest = url.pathPrefix.slice(fullPrefix.length + 1);
    const segments = rest.split('/');
    for (const segment of segments) {
      if (!segment || segment === '.' || segment === '..') return false;
      try {
        validateSegmentEncoding(segment);
      } catch {
        return false;
      }
    }
    return true;
  },
};

export const AppsParser = {
  parseList(payload: JsonObject | null): AppListPayload {
    if (!payload) throw new AppFailure('应用列表响应无效', 'invalid_response');
    const rawApps = Array.isArray(payload.apps) ? payload.apps : [];
    const apps = rawApps
      .filter((item): item is JsonObject => Boolean(item) && typeof item === 'object' && !Array.isArray(item))
      .map(item => {
        try {
          return appSummaryFromJson(item);
        } catch {
          return null;
        }
      })
      .filter((app): app is AppSummary => Boolean(app && app.key));
    const rawDiag = Array.isArray(payload.diagnostics) ? payload.diagnostics : [];
    const diagnostics: AppDiagnostic[] = rawDiag
      .filter((item): item is JsonObject => Boolean(item) && typeof item === 'object' && !Array.isArray(item))
      .map(item => ({
        code: strOrNull(item, 'path') ?? strOrNull(item, 'key') ?? undefined,
        message: str(item, 'message'),
      }));
    return { apps, diagnostics, raw: payload };
  },

  parseOpenRecord(payload: JsonObject | null): AppOpenRecord {
    if (!payload) throw new AppFailure('应用打开响应无效', 'invalid_response');
    const appObj = payload.app;
    if (!appObj || typeof appObj !== 'object' || Array.isArray(appObj)) {
      throw new AppFailure('应用打开响应缺少应用信息', 'invalid_app_record');
    }
    const app = appSummaryFromJson(appObj as JsonObject);
    if (!app.key || !AppKeys.parse(app.key)) {
      throw new AppFailure('应用标识无效', 'invalid_app_key');
    }
    const url = strOrNull(payload, 'url');
    if (!url) throw new AppFailure('应用打开响应缺少地址', 'invalid_app_record');
    const launchUrl = strOrNull(payload, 'launch_url');
    AppUrlPolicy.validateLaunchUrl(launchUrl);
    AppUrlPolicy.validateEntryUrl(url, app.key);
    const record = appOpenFromJson(payload);
    return {
      ...record,
      app,
    };
  },

  parseWorkerOpenEvent(raw: JsonObject): AppOpenRecord | null {
    if (str(raw, 'type') !== 'app-open') return null;
    if (str(raw, 'source') !== 'worker') return null;
    const appObj = raw.app;
    if (!appObj || typeof appObj !== 'object' || Array.isArray(appObj)) return null;
    try {
      return AppsParser.parseOpenRecord(appObj as JsonObject);
    } catch {
      return null;
    }
  },
};

export const AppLaunchPolicy = {
  ticketUsable(record: AppOpenRecord, nowMs: number): boolean {
    const ticket = record.launchTicket;
    if (!ticket || !ticket.trim()) return false;
    if (!record.ticketExpiresAt) return true;
    const parsed = Date.parse(record.ticketExpiresAt);
    if (!Number.isFinite(parsed)) return false;
    return parsed > nowMs;
  },

  prepare(
    record: AppOpenRecord,
    expectedKey: string | null | undefined,
    nowMs: number,
  ): { ticket: string; entry: ReturnType<typeof AppUrlPolicy.validateEntryUrl> } {
    const key = record.app?.key ?? '';
    if (!AppKeys.parse(key)) throw new AppFailure('应用标识无效', 'invalid_app_key');
    if (expectedKey && key !== expectedKey) {
      throw new AppFailure('应用响应与请求不匹配', 'app_mismatch');
    }
    AppUrlPolicy.validateLaunchUrl(record.launchUrl || null);
    const entry = AppUrlPolicy.validateEntryUrl(record.url, key);
    const ticket = record.launchTicket;
    if (!ticket || !ticket.trim()) {
      throw new AppFailure('应用启动票据缺失，请重新打开应用', 'missing_launch_ticket');
    }
    if (!AppLaunchPolicy.ticketUsable(record, nowMs)) {
      throw new AppFailure('应用启动票据已过期，请重新打开应用', 'expired_launch_ticket');
    }
    return { ticket, entry };
  },

  validateCookies(setCookies: string[], pathPrefix: string, origin: string): string[] {
    if (!setCookies.length) {
      throw new AppFailure('应用未返回会话 Cookie', 'missing_app_cookie');
    }
    let originPath = '/';
    try {
      originPath = parseBaseUrl(origin, { allowHttp: true, allowPathPrefix: true }).pathPrefix || '';
    } catch {
      originPath = '';
    }
    const expectedPath = `${originPath.replace(/\/+$/, '')}${pathPrefix}`;
    for (const raw of setCookies) {
      if (!raw || !raw.includes('=')) {
        throw new AppFailure('应用会话 Cookie 无效', 'invalid_app_cookie');
      }
      const pair = raw.split(';')[0];
      const name = pair.slice(0, pair.indexOf('=')).trim();
      if (!name.startsWith('xg_app_') || name.length <= 'xg_app_'.length) {
        throw new AppFailure('应用会话 Cookie 无效', 'invalid_app_cookie');
      }
      const attrs = raw
        .split(';')
        .slice(1)
        .map(attr => attr.trim());
      let pathValue: string | null = null;
      for (const attr of attrs) {
        const lower = attr.toLowerCase();
        if (lower.startsWith('domain=')) {
          throw new AppFailure('应用会话 Cookie 域无效', 'invalid_app_cookie');
        }
        if (lower.startsWith('path=')) {
          pathValue = attr.slice(attr.indexOf('=') + 1);
        }
      }
      if (pathValue !== expectedPath) {
        throw new AppFailure('应用会话 Cookie 路径不匹配', 'invalid_app_cookie');
      }
    }
    return setCookies;
  },

  cookieContextUrl(origin: string, entry: { relativeUrl: string }): string {
    const pathOnly = entry.relativeUrl.split('?')[0].split('#')[0];
    return `${origin.replace(/\/+$/, '')}${pathOnly}`;
  },
};

export interface AppLaunchExchange {
  appKey: string;
  entry: { relativeUrl: string; pathPrefix: string; pathSegments: string[] };
  redirectUrl: string;
  cookies: string[];
}

export class AppsRepository {
  private readonly relayWebOrigin: string;
  private readonly nowMs: () => number;

  constructor(options: { relayWebOrigin: string; nowMs?: () => number }) {
    this.relayWebOrigin = options.relayWebOrigin;
    this.nowMs = options.nowMs ?? Date.now;
  }

  async listApps(session: NodeSession): Promise<AppListPayload> {
    const payload = await session.client.getJson('/api/apps');
    if (!payload) throw new AppFailure('应用列表响应为空', 'invalid_response');
    return AppsParser.parseList(payload);
  }

  async startApp(session: NodeSession, key: string): Promise<AppSummary> {
    return this.postSummary(session, '/api/apps/start', key);
  }

  async stopApp(session: NodeSession, key: string): Promise<AppSummary> {
    return this.postSummary(session, '/api/apps/stop', key);
  }

  async closeApp(session: NodeSession, key: string): Promise<void> {
    await session.client.postJson('/api/apps/close', { key });
  }

  private async postSummary(session: NodeSession, path: string, key: string): Promise<AppSummary> {
    const payload = await session.client.postJson(path, { key });
    if (!payload) throw new AppFailure('应用操作响应为空', 'invalid_response');
    const summary = appSummaryFromJson(payload);
    if (summary.key && summary.key !== key) {
      throw new AppFailure('应用响应与请求不匹配', 'app_mismatch');
    }
    return summary;
  }

  async openApp(session: NodeSession, key: string): Promise<AppOpenRecord> {
    if (!AppKeys.parse(key)) throw new AppFailure('应用标识无效', 'invalid_app_key');
    const headers: Record<string, string> =
      session.relayAccess != null ? { Origin: this.relayWebOrigin } : {};
    const payload = await session.client.requestJson('POST', '/api/apps/open', { key }, { extraHeaders: headers });
    if (!payload) throw new AppFailure('应用打开响应为空', 'invalid_response');
    const record = AppsParser.parseOpenRecord(payload);
    if (record.app && record.app.key !== key) {
      throw new AppFailure('应用响应与请求不匹配', 'app_mismatch');
    }
    return record;
  }

  prepareLaunch(record: AppOpenRecord, expectedKey?: string | null) {
    return AppLaunchPolicy.prepare(record, expectedKey ?? null, this.nowMs());
  }

  async launchFromRecord(
    session: NodeSession,
    record: AppOpenRecord,
    expectedKey: string | null,
  ): Promise<AppLaunchExchange> {
    const prepared = this.prepareLaunch(record, expectedKey);
    const relay = session.relayAccess != null;
    const parentOrigin = relay ? this.relayWebOrigin : session.ref.origin.replace(/\/+$/, '');
    const httpOrigin = relay ? this.relayWebOrigin : null;
    let result;
    try {
      result = await session.client.postLaunchExchange(prepared.ticket, parentOrigin, httpOrigin);
    } catch (error) {
      if (error instanceof HarnessError) {
        throw new AppFailure(
          error.certificate ? '应用打开失败：节点证书不受信任' : `应用打开失败：${error.message || '网络错误'}`,
          error.certificate ? 'tls_certificate' : error.code,
          null,
          true,
        );
      }
      throw new AppFailure(
        `应用打开失败：${error instanceof Error ? error.message : '网络错误'}`,
        'network_error',
        null,
        true,
      );
    }
    if (result.status < 200 || result.status >= 300) {
      throw this.exchangeFailure(result, prepared.ticket);
    }
    const payload = parseJsonObject(result.bodyText);
    if (!payload) throw new AppFailure('应用交换响应无效', 'invalid_exchange_response');
    const redirect = strOrNull(payload, 'redirect_url');
    if (!redirect) throw new AppFailure('应用交换响应缺少跳转地址', 'invalid_redirect');
    const entry = AppUrlPolicy.validateEntryUrl(redirect, record.app?.key ?? '');
    const cookies = AppLaunchPolicy.validateCookies(result.setCookies, entry.pathPrefix, session.ref.origin);
    return {
      appKey: record.app?.key ?? '',
      entry,
      redirectUrl: redirect,
      cookies,
    };
  }

  private exchangeFailure(
    result: { status: number; bodyText: string },
    ticket: string,
  ): AppFailure {
    const payload = parseJsonObject(result.bodyText);
    const code = (payload && strOrNull(payload, 'code')) || `exchange_http_${result.status}`;
    const rawMessage = payload && strOrNull(payload, 'message');
    const fallback =
      code === 'invalid_launch_ticket'
        ? '应用启动票据无效或已过期，请重新打开应用'
        : code === 'forbidden_launch_origin'
          ? '应用启动来源校验失败，请重新打开应用'
          : code === 'invalid_launch'
            ? '应用启动参数无效'
            : code === 'app_session_required'
              ? '应用会话无效，请重新打开应用'
              : result.status === 401 || result.status === 403
                ? `应用交换被节点拒绝（${result.status}），请重新打开应用`
                : `应用交换失败（HTTP ${result.status}）`;
    const message = (rawMessage ?? fallback).replace(ticket, '[redacted]').slice(0, 200);
    return new AppFailure(message || fallback, code, result.status);
  }
}

export { AppsParser as AppParser, appSummaryFromJson };
