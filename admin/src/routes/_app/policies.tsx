import { useQuery, useQueryClient } from '@tanstack/react-query'
import { createFileRoute } from '@tanstack/react-router'
import { useState } from 'react'
import { toast } from 'sonner'

import { PageHeader } from '@/components/page-header'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Card, CardContent, CardHeader, CardTitle } from '@/components/ui/card'
import { Input } from '@/components/ui/input'
import { api } from '@/lib/api'
import {
  limitsSummary,
  parseLimitInput,
  permissionsSummary,
  validatePermissions,
} from '@/lib/adminLogic'
import type { PermissionValues } from '@/lib/types'

export const Route = createFileRoute('/_app/policies')({
  component: PoliciesPage,
})

const EMPTY: PermissionValues = {
  allow_login: true,
  allow_bind: true,
  allow_host_relay: true,
  allow_remote_access: true,
  allow_shared_access: true,
  max_bound_harnesses: null,
  max_online_harnesses: null,
  max_login_clients: null,
  max_remote_sessions: null,
}

function PermissionsEditor({
  value,
  onChange,
}: {
  value: PermissionValues
  onChange: (next: PermissionValues) => void
}) {
  const limits: Array<[keyof PermissionValues, string]> = [
    ['max_bound_harnesses', '绑定 Harness 数'],
    ['max_online_harnesses', '在线 Harness 数'],
    ['max_login_clients', '登录客户端数'],
    ['max_remote_sessions', '远程会话并发数'],
  ]
  const flags: Array<[keyof PermissionValues, string]> = [
    ['allow_login', '允许登录'],
    ['allow_bind', '允许绑定节点'],
    ['allow_host_relay', '允许节点开启中继'],
    ['allow_remote_access', '允许使用远程访问'],
    ['allow_shared_access', '允许跨账号共享'],
  ]
  return (
    <div className="flex flex-col gap-3">
      <div className="flex flex-wrap gap-3">
        {flags.map(([key, label]) => (
          <label key={key} className="flex items-center gap-1 text-sm">
            <input
              type="checkbox"
              checked={Boolean(value[key])}
              onChange={(event) => onChange({ ...value, [key]: event.target.checked })}
            />
            {label}
          </label>
        ))}
      </div>
      <div className="grid gap-2 sm:grid-cols-4">
        {limits.map(([key, label]) => (
          <label key={key} className="flex flex-col gap-1 text-xs text-muted-foreground">
            {label}（留空=不限，0=禁止）
            <Input
              value={value[key] === null ? '' : String(value[key])}
              onChange={(event) => onChange({ ...value, [key]: parseLimitInput(event.target.value) })}
            />
          </label>
        ))}
      </div>
    </div>
  )
}

function PoliciesPage() {
  const queryClient = useQueryClient()
  const [name, setName] = useState('')
  const [perms, setPerms] = useState<PermissionValues>(EMPTY)
  const [editingId, setEditingId] = useState<string | null>(null)
  const [editingVersion, setEditingVersion] = useState(0)
  const [assignUser, setAssignUser] = useState('')
  const [assignTemplate, setAssignTemplate] = useState('')

  const policies = useQuery({ queryKey: ['admin-policies'], queryFn: api.policies })
  const detail = useQuery({
    queryKey: ['admin-account-policy', assignUser],
    queryFn: () => api.accountPolicy(assignUser),
    enabled: Boolean(assignUser.trim()),
  })

  const refresh = async () => {
    await queryClient.invalidateQueries({ queryKey: ['admin-policies'] })
    if (assignUser.trim()) await queryClient.invalidateQueries({ queryKey: ['admin-account-policy'] })
  }

  const save = async () => {
    if (!name.trim()) {
      toast.error('模板名称必填')
      return
    }
    const invalid = validatePermissions(perms)
    if (invalid) {
      toast.error(invalid)
      return
    }
    try {
      if (editingId) {
        await api.updatePolicy(editingId, {
          expected_version: editingVersion,
          name: name.trim(),
          permissions: perms,
        })
        toast.success('模板已更新')
      } else {
        await api.createPolicy({ name: name.trim(), permissions: perms })
        toast.success('模板已创建')
      }
      setEditingId(null)
      setEditingVersion(0)
      setName('')
      setPerms(EMPTY)
      await refresh()
    } catch (error) {
      toast.error(error instanceof Error ? error.message : '保存失败')
    }
  }

  const assign = async () => {
    if (!assignUser.trim() || !assignTemplate) {
      toast.error('请输入账号 ID 并选择模板')
      return
    }
    if (!window.confirm('确认分配权限模板？降额会立即关闭超额登录/在线/访问槽。')) return
    try {
      await api.setAccountPolicy(assignUser.trim(), { template_id: assignTemplate })
      toast.success('账号权限已更新')
      await refresh()
    } catch (error) {
      toast.error(error instanceof Error ? error.message : '分配失败')
    }
  }

  return (
    <div className="flex flex-col gap-5">
      <PageHeader title="权限模板" description="可配置权限、四类配额与账号分配；0 表示禁止，留空表示不限。" />
      <Card>
        <CardHeader><CardTitle>{editingId ? `编辑模板 ${editingId}` : '新建模板'}</CardTitle></CardHeader>
        <CardContent className="flex flex-col gap-3">
          <Input className="max-w-sm" placeholder="模板名称" value={name} onChange={(e) => setName(e.target.value)} />
          <PermissionsEditor value={perms} onChange={setPerms} />
          <div className="flex gap-2">
            <Button onClick={() => void save()}>{editingId ? '保存修改' : '创建模板'}</Button>
            {editingId ? (
              <Button variant="outline" onClick={() => { setEditingId(null); setEditingVersion(0); setName(''); setPerms(EMPTY) }}>取消</Button>
            ) : null}
          </div>
        </CardContent>
      </Card>

      <Card>
        <CardHeader><CardTitle>模板列表</CardTitle></CardHeader>
        <CardContent className="overflow-x-auto">
          <table className="w-full min-w-[860px] text-left text-sm">
            <thead className="text-xs text-muted-foreground">
              <tr><th className="py-2 pr-3">名称</th><th className="py-2 pr-3">权限</th><th className="py-2 pr-3">配额</th><th className="py-2">操作</th></tr>
            </thead>
            <tbody>
              {policies.data?.templates.map((tpl) => (
                <tr key={tpl.id} className="border-t border-border/60">
                  <td className="py-2 pr-3"><div className="font-medium">{tpl.name}</div><div className="text-xs text-muted-foreground">{tpl.id} · v{tpl.version}</div>{tpl.is_default ? <Badge variant="secondary">默认</Badge> : null}</td>
                  <td className="py-2 pr-3 text-xs">{permissionsSummary(tpl.permissions)}</td>
                  <td className="py-2 pr-3 text-xs">{limitsSummary(tpl.permissions)}</td>
                  <td className="py-2"><Button size="sm" variant="outline" onClick={() => { setEditingId(tpl.id); setEditingVersion(tpl.version); setName(tpl.name); setPerms(tpl.permissions) }}>编辑</Button></td>
                </tr>
              ))}
            </tbody>
          </table>
        </CardContent>
      </Card>

      <Card>
        <CardHeader><CardTitle>账号分配与覆盖</CardTitle></CardHeader>
        <CardContent className="flex flex-col gap-3">
          <div className="flex flex-wrap gap-2">
            <Input className="max-w-xs" placeholder="账号 ID" value={assignUser} onChange={(e) => setAssignUser(e.target.value)} />
            <select className="h-9 rounded-md border border-input bg-background px-2 text-sm" value={assignTemplate} onChange={(e) => setAssignTemplate(e.target.value)}>
              <option value="">选择模板</option>
              {policies.data?.templates.map((tpl) => <option key={tpl.id} value={tpl.id}>{tpl.name} (v{tpl.version})</option>)}
            </select>
            <Button onClick={() => void assign()}>分配模板</Button>
          </div>
          {detail.data ? (
            <div className="rounded-lg border border-border/70 p-3 text-xs">
              <div className="font-medium">{detail.data.user.email} · {detail.data.effective.template_name ?? '无模板'} ({detail.data.effective.source}) v{detail.data.effective.version}</div>
              <div className="mt-1 text-muted-foreground">已用：绑定 {detail.data.usage.bound_harnesses} · 在线 {detail.data.usage.online_harnesses} · 登录客户端 {detail.data.usage.login_clients} · 远程会话 {detail.data.usage.remote_sessions}</div>
              <pre className="mt-2 overflow-x-auto">{JSON.stringify(detail.data.effective.permissions, null, 2)}</pre>
            </div>
          ) : null}
        </CardContent>
      </Card>
    </div>
  )
}
