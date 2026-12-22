export interface ServerUser {
  id: string
  email: string
  created_at: string
  role: 'user' | 'admin' | string
}

export interface AuthResponse {
  user: ServerUser
  csrf_token?: string
}

export interface MeResponse {
  user: ServerUser
  session: {
    id: string
    kind: string
    scopes: string[]
    created_at: string
    expires_at: string
  }
}

export interface AdminStats {
  users_total: number
  users_7d: number
  users_30d: number
  users_disabled: number
  sessions_active: number
  harnesses: number
  claimed_keys: number
  invites_issued: number
  invites_used: number
  invites_remaining: number
}

export interface Invite {
  id: string
  code: string
  max_uses: number
  used_count: number
  expires_at: string | null
  note: string | null
  created_by: string | null
  created_at: string
  revoked_at: string | null
}

export interface AdminUser {
  id: string
  email: string
  role: 'user' | 'admin' | string
  created_at: string
  disabled_at: string | null
  invite_code_id: string | null
  invite_code: string | null
}

export interface Paged<T> {
  list: T[]
  total: number
}

export interface PermissionValues {
  allow_login: boolean
  allow_bind: boolean
  allow_host_relay: boolean
  allow_remote_access: boolean
  allow_shared_access: boolean
  max_bound_harnesses: number | null
  max_online_harnesses: number | null
  max_login_clients: number | null
  max_remote_sessions: number | null
}

export interface PolicyTemplate {
  id: string
  name: string
  permissions: PermissionValues
  is_builtin: boolean
  is_default: boolean
  version: number
  created_at: string
  updated_at: string
}

export interface UsageCounts {
  bound_harnesses: number
  online_harnesses: number
  login_clients: number
  remote_sessions: number
}

export interface BanRecord {
  id: string
  subject_type: string
  subject_id: string
  scope: string
  reason: string
  created_by: string | null
  created_at: string
  starts_at: string
  expires_at: string | null
  lifted_by: string | null
  lifted_at: string | null
  lift_reason: string | null
}

export interface RelayPolicyView {
  protocol?: string | null
  status: string
  public_origin?: string | null
  policy_epoch: number
  reason_code?: string | null
}

export interface AdminHarness {
  id: string
  name: string
  owner_account_id: string | null
  owner_email: string | null
  last_seen: string | null
  relay: RelayPolicyView
  relay_label: string | null
  relay_policy_epoch: number
  online: boolean
}

export interface AdminClient {
  id: string
  user_id: string
  email: string
  label: string | null
  client_kind: string
  created_at: string
  revoked_at: string | null
  last_seen_at: string
  active_sessions: number
  banned: boolean
}

export interface RelayAccessSession {
  id: string
  user_id: string
  client_id: string
  login_session_id?: string
  harness_id: string
  key_id: string
  origin: string
  generation?: number
  policy_epoch?: number
  created_at?: string
  expires_at?: string
  renew_after?: string
  status?: string
  ended_at?: string | null
}

export interface UsageSummary {
  generated_at: string
  today: string
  totals: { upload_bytes: number; download_bytes: number; requests: number }
  today_totals: { upload_bytes: number; download_bytes: number; requests: number }
  month_totals: { upload_bytes: number; download_bytes: number; requests: number }
  group_by: string
  groups: Array<{ key: string; upload_bytes: number; download_bytes: number; requests: number }>
  meter?: Record<string, unknown>
  metrics?: Record<string, unknown>
}

export interface AdminAuditLog {
  id: string
  actor_user_id: string | null
  action: string
  target_type: string
  target_id: string | null
  summary: string
  outcome: string
  correlation_id: string
  created_at: string
}

export interface RelayOverview {
  relay_enabled: boolean
  pilot_nodes?: string[]
  pilot_node_count: number
  online_harnesses: number
  active_streams: number
  pending_streams: number
  active_access_sessions: number
  metrics: Record<string, number>
  usage: UsageSummary
  usage_meter: Record<string, unknown>
}

export interface RelaySettings {
  enabled: boolean
  pilot_nodes: string[]
  updated_at: string
  updated_by: string | null
}
