import { useAuthStore } from '@/stores/auth'

import type {
  AdminAuditLog,
  AdminClient,
  AdminHarness,
  AdminStats,
  AdminUser,
  AuthResponse,
  BanRecord,
  Invite,
  MeResponse,
  PermissionValues,
  PolicyTemplate,
  RelayAccessSession,
  RelayOverview,
  RelayPolicyView,
  RelaySettings,
  UsageSummary,
} from './types'

const BASE = import.meta.env.VITE_API_BASE || ''
const PREFIX = '/v1'

export class ApiError extends Error {
  code: string
  status: number

  constructor(message: string, options: { code?: string; status?: number } = {}) {
    super(message)
    this.name = 'ApiError'
    this.code = options.code ?? 'error'
    this.status = options.status ?? 0
  }
}

type QueryValue = string | number | boolean | null | undefined

export function toQuery(params: Record<string, QueryValue>): string {
  const search = new URLSearchParams()
  for (const [key, value] of Object.entries(params)) {
    if (value === undefined || value === null || value === '') continue
    search.set(key, String(value))
  }
  const result = search.toString()
  return result ? `?${result}` : ''
}

function readCookie(name: string): string | null {
  if (typeof document === 'undefined' || !document.cookie) return null
  for (const part of document.cookie.split(';')) {
    const [key, ...rest] = part.trim().split('=')
    if (key === name) return decodeURIComponent(rest.join('='))
  }
  return null
}

type RequestOptions = {
  method?: 'GET' | 'POST' | 'PUT' | 'PATCH' | 'DELETE'
  body?: unknown
  signal?: AbortSignal
}

async function request<T>(path: string, options: RequestOptions = {}): Promise<T> {
  const method = options.method ?? 'GET'
  const headers: Record<string, string> = { Accept: 'application/json' }
  if (options.body !== undefined) headers['content-type'] = 'application/json'
  if (method !== 'GET') {
    const csrf = readCookie('xg_csrf')
    if (csrf) headers['X-CSRF-Token'] = csrf
  }

  let response: Response
  try {
    response = await fetch(`${BASE}${PREFIX}${path}`, {
      method,
      headers,
      credentials: 'same-origin',
      body: options.body === undefined ? undefined : JSON.stringify(options.body),
      signal: options.signal,
    })
  } catch (error) {
    if (error instanceof DOMException && error.name === 'AbortError') throw error
    throw new ApiError('网络异常，请检查服务是否启动')
  }

  let payload: unknown = null
  const text = await response.text().catch(() => '')
  if (text) {
    try {
      payload = JSON.parse(text)
    } catch {
      payload = null
    }
  }

  if (!response.ok) {
    const record =
      payload && typeof payload === 'object' ? (payload as Record<string, unknown>) : {}
    const code = typeof record.code === 'string' ? record.code : `http_${response.status}`
    const message =
      typeof record.message === 'string' && record.message
        ? record.message
        : response.statusText || `请求失败（HTTP ${response.status}）`
    if (
      (response.status === 401 || code === 'admin_required') &&
      !path.startsWith('/auth/login')
    ) {
      useAuthStore.getState().logout()
      if (window.location.pathname !== '/login') window.location.assign('/login')
    }
    throw new ApiError(message, { code, status: response.status })
  }
  return payload as T
}

export const api = {
  login: (email: string, password: string) =>
    request<AuthResponse>('/auth/login', {
      method: 'POST',
      body: { email, password, client: 'web' },
    }),

  me: () => request<MeResponse>('/auth/me'),

  logout: () => request<{ ok: boolean }>('/auth/logout', { method: 'POST', body: {} }),

  stats: () => request<AdminStats>('/admin/stats'),

  invites: () =>
    request<{ invites: Invite[] }>('/admin/invites').then((data) => data.invites),

  createInvite: (body: {
    max_uses?: number
    expires_at?: string | null
    note?: string | null
  }) =>
    request<{ invite: Invite }>('/admin/invites', { method: 'POST', body }).then(
      (data) => data.invite,
    ),

  revokeInvite: (id: string) =>
    request<{ ok: boolean }>(`/admin/invites/${encodeURIComponent(id)}`, {
      method: 'DELETE',
    }),

  users: (params: {
    search?: string
    page?: number
    page_size?: number
    status?: string | null
  }) => request<{ users: AdminUser[]; total: number }>(`/admin/users${toQuery(params)}`),

  updateUser: (id: string, body: { role?: 'user' | 'admin'; disabled?: boolean }) =>
    request<{ user: AdminUser }>(`/admin/users/${encodeURIComponent(id)}`, {
      method: 'PATCH',
      body,
    }).then((data) => data.user),

  relayOverview: () => request<RelayOverview>('/admin/relay/overview'),

  relaySettings: () => request<RelaySettings>('/admin/relay/settings'),

  setRelaySettings: (body: { enabled: boolean; pilot_nodes: string[]; reason: string }) =>
    request<RelaySettings>('/admin/relay/settings', { method: 'PUT', body }),

  policies: () =>
    request<{ templates: PolicyTemplate[]; default_template_id: string | null }>(
      '/admin/policies',
    ),

  createPolicy: (body: { name: string; permissions: PermissionValues }) =>
    request<{ template: PolicyTemplate }>('/admin/policies', {
      method: 'POST',
      body,
    }).then((data) => data.template),

  updatePolicy: (
    id: string,
    body: { expected_version: number; name?: string; permissions?: PermissionValues },
  ) =>
    request<{ template: PolicyTemplate }>(`/admin/policies/${encodeURIComponent(id)}`, {
      method: 'PATCH',
      body,
    }).then((data) => data.template),

  accountPolicy: (id: string) =>
    request<{
      user: AdminUser
      effective: {
        account_id: string
        source: string
        template_id: string | null
        template_name: string | null
        version: number
        permissions: PermissionValues
      }
      usage: { bound_harnesses: number; online_harnesses: number; login_clients: number; remote_sessions: number }
    }>(`/admin/users/${encodeURIComponent(id)}/policy`),

  setAccountPolicy: (
    id: string,
    body: {
      template_id?: string
      overrides?: Partial<Record<keyof PermissionValues, unknown>>
      expected_version?: number
    },
  ) =>
    request<{ effective: unknown; usage: unknown }>(
      `/admin/users/${encodeURIComponent(id)}/policy`,
      { method: 'PUT', body },
    ),

  bans: (params: { subject_type?: string; subject_id?: string; active?: boolean } = {}) =>
    request<{ bans: BanRecord[]; now: string }>(`/admin/bans${toQuery(params)}`),

  createBan: (body: {
    subject_type: string
    subject_id: string
    scope: string
    reason: string
    expires_at?: string
  }) =>
    request<{ ban: BanRecord }>('/admin/bans', { method: 'POST', body }).then(
      (data) => data.ban,
    ),

  liftBan: (id: string, reason: string) =>
    request<{ ban: BanRecord }>(`/admin/bans/${encodeURIComponent(id)}`, {
      method: 'DELETE',
      body: { reason },
    }).then((data) => data.ban),

  harnesses: (params: { search?: string } = {}) =>
    request<{ harnesses: AdminHarness[] }>(`/admin/harnesses${toQuery(params)}`),

  setHarnessOwner: (
    id: string,
    body: { owner_account_id: string | null; reason: string },
  ) =>
    request<{ ok: boolean }>(`/admin/harnesses/${encodeURIComponent(id)}/owner`, {
      method: 'PUT',
      body,
    }),

  harnessRelayPolicy: (
    id: string,
    body: { action: 'revoke' | 'approve'; reason: string; expected_epoch?: number },
  ) =>
    request<{ relay: RelayPolicyView }>(
      `/admin/harnesses/${encodeURIComponent(id)}/relay-policy`,
      { method: 'PUT', body },
    ).then((data) => data.relay),

  clients: (params: { user_id?: string } = {}) =>
    request<{ clients: AdminClient[] }>(`/admin/clients${toQuery(params)}`),

  revokeClient: (id: string, reason: string) =>
    request<{ ok: boolean }>(`/admin/clients/${encodeURIComponent(id)}${toQuery({ reason })}`, {
      method: 'DELETE',
    }),

  relaySessions: () =>
    request<{ active: RelayAccessSession[]; recent: RelayAccessSession[] }>(
      '/admin/relay-sessions',
    ),

  endRelaySession: (id: string, reason: string) =>
    request<{ ok: boolean }>(`/admin/relay-sessions/${encodeURIComponent(id)}`, {
      method: 'DELETE',
      body: { reason },
    }),

  usage: (params: { from?: string; to?: string; group_by?: string; limit?: number } = {}) =>
    request<UsageSummary>(`/admin/usage${toQuery(params)}`),

  audit: (params: { actor?: string; action?: string; target_type?: string; limit?: number } = {}) =>
    request<{ logs: AdminAuditLog[] }>(`/admin/audit${toQuery(params)}`),
}
