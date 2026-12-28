import { JsonObject } from './json';

export const SEARCH_PROVIDER_OPTIONS = [
  { value: 'off', labelKey: 'search.serviceDisabled' },
  { value: 'bocha', labelKey: 'search.serviceBocha' },
  { value: 'brave', labelKey: 'search.serviceBrave' },
  { value: 'deepseek', labelKey: 'search.serviceDeepSeek' },
  { value: 'duckduckgo', labelKey: 'search.serviceDuckDuckGo' },
] as const;

export const SEARCH_MODE_OPTIONS = [
  { value: 'speed', labelKey: 'search.modeSpeed' },
  { value: 'balanced', labelKey: 'search.modeBalanced' },
  { value: 'quality', labelKey: 'search.modeQuality' },
] as const;

export const PERMISSION_OPTIONS = [
  { value: 'read-only', labelKey: 'general.permissionReadOnly' },
  { value: 'workspace-write', labelKey: 'general.permissionWorkspace' },
  { value: 'danger-full-access', labelKey: 'general.permissionFull' },
] as const;

export const APPROVAL_POLICY_OPTIONS = [
  { value: 'always', labelKey: 'general.approvalAlways' },
  { value: 'ask', labelKey: 'general.approvalAsk' },
  { value: 'never', labelKey: 'general.approvalNever' },
] as const;

export const BUSY_SEND_OPTIONS = [
  { value: 'queue', labelKey: 'general.busyQueue' },
  { value: 'now', labelKey: 'general.busySteer' },
] as const;

export const APPEARANCE_FIELDS = [
  'busySend',
  'afterDispatch',
  'multiTask',
  'onCrashTasks',
  'onInterrupt',
  'imageRead',
  'transcriptView',
  'collapseTiming',
  'foldedReplies',
  'codeBlockCollapsed',
] as const;

export function validateProxyUrl(raw: string): string | null {
  const value = raw.trim();
  if (!value) return null;
  if (/\s/.test(value)) return 'proxy.invalid';
  let url: URL;
  try {
    url = new URL(value);
  } catch {
    return 'proxy.invalid';
  }
  if (url.protocol !== 'http:' && url.protocol !== 'https:') return 'proxy.invalid';
  if (!url.hostname) return 'proxy.invalid';
  if (url.username || url.password) return 'proxy.invalid';
  if (url.pathname && url.pathname !== '/') return 'proxy.invalid';
  return null;
}

export function sanitizeProxySummary(raw: string | null | undefined): string {
  const value = (raw ?? '').trim();
  if (!value) return '';
  try {
    const parsed = new URL(value);
    return `${parsed.protocol}//${parsed.host}`;
  } catch {
    return '';
  }
}

export function validateContextSizeK(raw: string | number): number | null {
  const text = String(raw).trim();
  if (!/^\d+$/.test(text)) return null;
  const n = Number(text);
  if (!Number.isInteger(n) || n < 8 || n > 1024) return null;
  return n;
}

export function providerIsEditable(provider: { source: string }): {
  canEditName: boolean;
  canEditUrl: boolean;
  canEditModels: boolean;
  canEditApiKey: boolean;
  canDelete: boolean;
} {
  if (provider.source === 'custom') {
    return {
      canEditName: true,
      canEditUrl: true,
      canEditModels: true,
      canEditApiKey: true,
      canDelete: true,
    };
  }
  return {
    canEditName: false,
    canEditUrl: false,
    canEditModels: false,
    canEditApiKey: true,
    canDelete: false,
  };
}

/** Providers whose fetch button hits the live listing without a typed URL. */
export function providerFetchesRemote(id: string | null | undefined): boolean {
  return (id ?? '').trim() === 'opencode-go';
}

export function validateProviderForm(form: {
  displayName: string;
  baseUrl: string;
  source: string;
  models: Array<{ id: string; contextWindow: number | null }>;
  apiKey: string;
}): string | null {
  if (!form.displayName.trim()) return 'models.nameRequired';
  if (form.source === 'custom' && !form.baseUrl.trim()) return 'models.urlRequired';
  if (form.baseUrl.trim()) {
    const value = form.baseUrl.trim();
    if (!/^https?:\/\//i.test(value)) return 'models.urlRequired';
    try {
      const parsed = new URL(value);
      if (!parsed.hostname) return 'models.urlRequired';
    } catch {
      return 'models.urlRequired';
    }
  }
  if (!form.models.length) return 'models.modelsRequired';
  if (form.models.some(model => !model.id.trim())) return 'models.modelsRequired';
  if (
    form.models.some(
      model =>
        model.contextWindow != null &&
        (!Number.isInteger(model.contextWindow) || model.contextWindow <= 0),
    )
  ) {
    return 'models.contextRange';
  }
  return null;
}

export function parseEnvLines(raw: string): { entries: Array<{ key: string; value: string }>; error: boolean } {
  const entries: Array<{ key: string; value: string }> = [];
  for (const line of raw.split(/\r?\n/)) {
    const trimmed = line.trim();
    if (!trimmed) continue;
    const eq = trimmed.indexOf('=');
    if (eq <= 0) return { entries: [], error: true };
    const key = trimmed.slice(0, eq).trim();
    if (!/^[A-Za-z_][A-Za-z0-9_]*$/.test(key)) return { entries: [], error: true };
    entries.push({ key, value: trimmed.slice(eq + 1) });
  }
  return { entries, error: false };
}

export function parseHeaderLines(raw: string): { entries: Array<{ key: string; value: string }>; error: boolean } {
  const entries: Array<{ key: string; value: string }> = [];
  for (const line of raw.split(/\r?\n/)) {
    const trimmed = line.trim();
    if (!trimmed) continue;
    const colon = trimmed.indexOf(':');
    if (colon <= 0) return { entries: [], error: true };
    const key = trimmed.slice(0, colon).trim();
    if (!/^[A-Za-z0-9!#$%&'*+.^_`|~-]+$/.test(key)) return { entries: [], error: true };
    entries.push({ key, value: trimmed.slice(colon + 1).trim() });
  }
  return { entries, error: false };
}

export function buildSettingsPatch(
  original: JsonObject,
  draft: JsonObject,
  options: { clearKeys?: string[] } = {},
): JsonObject {
  const patch: JsonObject = {};
  const clear = new Set(options.clearKeys ?? []);
  for (const [key, value] of Object.entries(draft)) {
    if (key === 'id' || key === 'confirm') continue;
    if (original[key] === value) continue;
    if (value === undefined) continue;
    if (key.toLowerCase().includes('key') && typeof value === 'string' && !value.trim()) continue;
    patch[key] = value;
  }
  for (const key of clear) patch[key] = true;
  return patch;
}

export function buildProviderPayload(form: {
  id?: string | null;
  displayName: string;
  baseUrl: string;
  source: string;
  apiKey: string;
  models: Array<{ id: string; name?: string; contextWindow?: number | null; reasoningEfforts?: unknown }>;
  env?: string[];
  baseUrlEnv?: string[];
  retryMode?: string | null;
}): JsonObject {
  const body: JsonObject = {
    displayName: form.displayName.trim(),
    baseUrl: form.baseUrl.trim(),
    source: form.source,
    models: form.models.map(model => {
      const out: JsonObject = { id: model.id.trim() };
      if (model.name && model.name !== model.id) out.name = model.name;
      if (model.contextWindow != null) out.contextWindow = model.contextWindow;
      if (model.reasoningEfforts != null) out.reasoningEfforts = model.reasoningEfforts;
      return out;
    }),
  };
  if (form.id) body.id = form.id;
  if (form.apiKey.trim()) body.apiKey = form.apiKey.trim();
  if (form.env && form.env.length) body.env = form.env;
  if (form.baseUrlEnv && form.baseUrlEnv.length) body.baseUrlEnv = form.baseUrlEnv;
  if (form.retryMode) body.retryMode = form.retryMode;
  return body;
}

export function buildMcpPayload(draft: {
  name: string;
  transport: 'stdio' | 'http' | 'sse';
  enabled: boolean;
  command?: string;
  args?: string;
  cwd?: string;
  env?: string;
  url?: string;
  headers?: string;
}): { payload: JsonObject | null; error: 'mcp.invalidEnv' | 'mcp.invalidHeader' | null } {
  const base: JsonObject = {
    name: draft.name.trim(),
    transport: draft.transport,
    enabled: draft.enabled,
  };
  if (draft.transport === 'stdio') {
    const env = parseEnvLines(draft.env ?? '');
    if (env.error) return { payload: null, error: 'mcp.invalidEnv' };
    base.command = (draft.command ?? '').trim();
    base.args = (draft.args ?? '')
      .split(/\r?\n/)
      .map(line => line.trim())
      .filter(Boolean);
    base.cwd = (draft.cwd ?? '').trim();
    base.env = env.entries;
  } else {
    const headers = parseHeaderLines(draft.headers ?? '');
    if (headers.error) return { payload: null, error: 'mcp.invalidHeader' };
    base.url = (draft.url ?? '').trim();
    base.headers = headers.entries;
  }
  return { payload: base, error: null };
}

export function isSensitiveKeyName(key: string): boolean {
  return /(key|token|secret|password|authorization|cookie)/i.test(key);
}

export function maskSecret(value: string): string {
  if (!value) return '';
  return '••••••••';
}
