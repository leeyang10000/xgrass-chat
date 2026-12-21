import test from 'node:test'
import assert from 'node:assert/strict'

import {
  banIsActive,
  formatBytes,
  limitsSummary,
  parseLimitInput,
  permissionsSummary,
  relayPolicyAction,
  validateBanForm,
  validatePermissions,
} from '../src/lib/adminLogic.ts'

const basePermissions = {
  allow_login: true,
  allow_bind: true,
  allow_host_relay: true,
  allow_remote_access: true,
  allow_shared_access: false,
  max_bound_harnesses: 2,
  max_online_harnesses: 1,
  max_login_clients: 3,
  max_remote_sessions: 1,
}

test('quota inputs distinguish unlimited, zero and invalid values', () => {
  assert.equal(parseLimitInput(''), null)
  assert.equal(parseLimitInput('   '), null)
  assert.equal(parseLimitInput('0'), 0)
  assert.equal(parseLimitInput('12'), 12)
  assert.ok(Number.isNaN(parseLimitInput('-1')))
  assert.ok(Number.isNaN(parseLimitInput('1.5')))
  assert.ok(Number.isNaN(parseLimitInput('abc')))
})

test('permission validation rejects invalid quotas before submit', () => {
  assert.equal(validatePermissions(basePermissions), null)
  assert.equal(validatePermissions({ ...basePermissions, max_login_clients: null }), null)
  assert.equal(validatePermissions({ ...basePermissions, max_remote_sessions: 0 }), null)
  assert.match(
    validatePermissions({ ...basePermissions, max_bound_harnesses: -1 }),
    /绑定 Harness/,
  )
  assert.match(
    validatePermissions({ ...basePermissions, max_online_harnesses: Number.NaN }),
    /在线 Harness/,
  )
  assert.match(
    validatePermissions({ ...basePermissions, max_remote_sessions: 1.5 }),
    /远程会话/,
  )
})

test('permission summaries expose enabled flags and quota values', () => {
  assert.equal(
    permissionsSummary(basePermissions),
    '允许登录、允许绑定节点、允许节点开启中继、允许使用远程访问',
  )
  assert.ok(limitsSummary({ ...basePermissions, max_login_clients: null }).includes('登录客户端数 不限'))
  assert.ok(limitsSummary(basePermissions).includes('远程会话并发数 1'))
})

test('ban form requires subject, reason and valid RFC3339 expiry', () => {
  const valid = {
    subject_type: 'user',
    subject_id: 'usr_1',
    scope: 'remote',
    reason: 'abuse',
    expires_at: '2026-12-31T00:00:00Z',
  }
  assert.equal(validateBanForm(valid), null)
  assert.match(validateBanForm({ ...valid, subject_type: 'host' }), /类型/)
  assert.match(validateBanForm({ ...valid, subject_id: ' ' }), /主体 ID/)
  assert.match(validateBanForm({ ...valid, reason: '   ' }), /原因/)
  assert.match(validateBanForm({ ...valid, reason: 'x'.repeat(501) }), /500/)
  assert.match(validateBanForm({ ...valid, scope: 'everything' }), /范围/)
  assert.match(validateBanForm({ ...valid, expires_at: 'tomorrow' }), /RFC3339/)
})

test('ban activity and relay policy action follow timestamps and status', () => {
  const base = {
    id: 'ban_1',
    subject_type: 'user',
    subject_id: 'usr_1',
    scope: 'remote',
    reason: 'test',
    created_by: 'admin_1',
    created_at: '2026-01-01T00:00:00Z',
    starts_at: '2026-01-01T00:00:00Z',
    expires_at: '2026-01-02T00:00:00Z',
    lifted_by: null,
    lifted_at: null,
    lift_reason: null,
  }
  assert.equal(banIsActive(base, Date.parse('2026-01-01T12:00:00Z')), true)
  assert.equal(banIsActive(base, Date.parse('2026-01-02T00:00:01Z')), false)
  assert.equal(banIsActive({ ...base, lifted_at: '2026-01-01T06:00:00Z' }, Date.parse('2026-01-01T12:00:00Z')), false)
  assert.equal(banIsActive({ ...base, expires_at: null }, Date.parse('2030-01-01T00:00:00Z')), true)
  assert.equal(relayPolicyAction('revoked'), 'approve')
  assert.equal(relayPolicyAction('ready'), 'revoke')
  assert.equal(relayPolicyAction('offline'), 'revoke')
})

test('usage byte formatter is deterministic and zero safe', () => {
  assert.equal(formatBytes(0), '0 B')
  assert.equal(formatBytes(512), '512 B')
  assert.equal(formatBytes(2048), '2.0 KiB')
  assert.equal(formatBytes(5 * 1024 * 1024), '5.0 MiB')
  assert.equal(formatBytes(3 * 1024 * 1024 * 1024), '3.00 GiB')
  assert.equal(formatBytes(-1), '0 B')
})
