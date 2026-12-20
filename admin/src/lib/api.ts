import { useAuthStore } from '@/stores/auth'

import type {
  AdminStats,
  AdminUser,
  AuthResponse,
  Invite,
  MeResponse,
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
}
