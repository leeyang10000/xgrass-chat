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
