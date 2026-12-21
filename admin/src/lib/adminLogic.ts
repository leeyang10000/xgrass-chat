import type { BanRecord, PermissionValues } from './types'

export interface BanFormInput {
  subject_type: string
  subject_id: string
  scope: string
  reason: string
  expires_at?: string
}

const PERMISSION_FLAGS: Array<[keyof PermissionValues, string]> = [
  ['allow_login', '允许登录'],
  ['allow_bind', '允许绑定节点'],
  ['allow_host_relay', '允许节点开启中继'],
  ['allow_remote_access', '允许使用远程访问'],
  ['allow_shared_access', '允许跨账号共享'],
]

const PERMISSION_LIMITS: Array<[keyof PermissionValues, string]> = [
  ['max_bound_harnesses', '绑定 Harness 数'],
  ['max_online_harnesses', '在线 Harness 数'],
  ['max_login_clients', '登录客户端数'],
  ['max_remote_sessions', '远程会话并发数'],
]

/**
 * Parse a quota input: blank means unlimited (null), non-negative integers are
 * allowed, 0 means forbidden, anything else returns NaN so validation rejects
 * it before sending (never silently converts NaN to JSON null).
 */
export function parseLimitInput(raw: string): number | null {
  if (!raw.trim()) return null
  const parsed = Number(raw)
  if (!Number.isFinite(parsed) || !Number.isInteger(parsed) || parsed < 0) {
    return Number.NaN
  }
  return parsed
}

export function validatePermissions(value: PermissionValues): string | null {
  for (const [key, label] of PERMISSION_LIMITS) {
    const limit = value[key]
    if (limit === null) continue
    if (typeof limit !== 'number' || !Number.isFinite(limit) || !Number.isInteger(limit) || limit < 0) {
      return `${label}必须是非负整数或留空（不限）`
    }
  }
  return null
}

export function permissionsSummary(value: PermissionValues): string {
  return PERMISSION_FLAGS.filter(([key]) => Boolean(value[key]))
    .map(([, label]) => label)
    .join('、')
}

export function limitsSummary(value: PermissionValues): string {
  return PERMISSION_LIMITS.map(([key, label]) => `${label} ${value[key] ?? '不限'}`).join(' · ')
}

export function validateBanForm(input: BanFormInput): string | null {
  if (!['user', 'harness', 'client'].includes(input.subject_type)) {
    return '封禁主体类型无效'
  }
  if (!input.subject_id.trim()) return '主体 ID 必填'
  if (!['all', 'remote'].includes(input.scope)) return '封禁范围无效'
  const reason = input.reason.trim()
  if (!reason) return '封禁原因必填'
  if (reason.length > 500) return '封禁原因不得超过 500 字符'
  const expires = input.expires_at?.trim()
  if (expires) {
    const parsed = Date.parse(expires)
    if (!Number.isFinite(parsed) || !/^\d{4}-\d{2}-\d{2}T/.test(expires)) {
      return '到期时间需为 RFC3339（如 2026-12-31T00:00:00Z）或留空'
    }
  }
  return null
}

export function banIsActive(ban: BanRecord, nowMs: number): boolean {
  if (ban.lifted_at) return false
  if (!ban.expires_at) return true
  const expires = Date.parse(ban.expires_at)
  return Number.isFinite(expires) && expires > nowMs
}

export function relayPolicyAction(status: string): 'revoke' | 'approve' {
  return status === 'revoked' ? 'approve' : 'revoke'
}

export function formatBytes(value: number): string {
  if (!Number.isFinite(value) || value <= 0) return '0 B'
  if (value < 1024) return `${value} B`
  if (value < 1024 * 1024) return `${(value / 1024).toFixed(1)} KiB`
  if (value < 1024 * 1024 * 1024) return `${(value / 1024 / 1024).toFixed(1)} MiB`
  return `${(value / 1024 / 1024 / 1024).toFixed(2)} GiB`
}
