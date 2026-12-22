import { useQuery, useQueryClient } from '@tanstack/react-query'
import { createFileRoute } from '@tanstack/react-router'
import { useEffect, useState } from 'react'
import { toast } from 'sonner'

import { PageHeader } from '@/components/page-header'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Card, CardContent, CardHeader, CardTitle } from '@/components/ui/card'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import { Switch } from '@/components/ui/switch'
import { Textarea } from '@/components/ui/textarea'
import { api } from '@/lib/api'

export const Route = createFileRoute('/_app/relay-devices')({
  component: RelayDevicesPage,
})

function RelayDevicesPage() {
  const [tab, setTab] = useState<'harnesses' | 'clients'>('harnesses')
  const [search, setSearch] = useState('')
  const [userId, setUserId] = useState('')
  const [pilotDraft, setPilotDraft] = useState('')
  const [settingsBusy, setSettingsBusy] = useState(false)
  const queryClient = useQueryClient()
  const settings = useQuery({
    queryKey: ['admin-relay-settings'],
    queryFn: api.relaySettings,
  })

  const harnesses = useQuery({
    queryKey: ['admin-harnesses', search],
    queryFn: () => api.harnesses({ search }),
  })
  const clients = useQuery({
    queryKey: ['admin-clients', userId],
    queryFn: () => api.clients({ user_id: userId || undefined }),
  })

  useEffect(() => {
    if (settings.data) {
      setPilotDraft(settings.data.pilot_nodes.join('\n'))
    }
  }, [settings.data])

  const refresh = async () => {
    await Promise.all([
      queryClient.invalidateQueries({ queryKey: ['admin-harnesses'] }),
      queryClient.invalidateQueries({ queryKey: ['admin-clients'] }),
      queryClient.invalidateQueries({ queryKey: ['admin-relay-settings'] }),
      queryClient.invalidateQueries({ queryKey: ['relay-overview'] }),
    ])
  }

  const parsePilotDraft = () =>
    pilotDraft
      .split(/[\n,]/)
      .map((item) => item.trim())
      .filter(Boolean)

  const saveSettings = async (enabled: boolean, pilot_nodes: string[], reasonPrompt: string) => {
    const reason = window.prompt(reasonPrompt)
    if (!reason?.trim()) return
    setSettingsBusy(true)
    try {
      await api.setRelaySettings({
        enabled,
        pilot_nodes,
        reason: reason.trim(),
      })
      toast.success('中继设置已更新')
      await refresh()
    } catch (error) {
      toast.error(error instanceof Error ? error.message : '操作失败')
    } finally {
      setSettingsBusy(false)
    }
  }

  const relayPolicy = async (
    id: string,
    action: 'revoke' | 'approve',
    epoch: number,
  ) => {
    const reason = window.prompt(
      action === 'revoke' ? '请输入撤销远程访问的原因' : '请输入重新批准的原因',
    )
    if (!reason?.trim()) return
    if (!window.confirm(`确认${action === 'revoke' ? '撤销' : '重新批准'}该节点的远程访问？`)) return
    try {
      await api.harnessRelayPolicy(id, {
        action,
        reason: reason.trim(),
        expected_epoch: epoch,
      })
      toast.success('远程访问策略已更新')
      await refresh()
    } catch (error) {
      toast.error(error instanceof Error ? error.message : '操作失败')
    }
  }

  const setOwner = async (id: string, current: string | null) => {
    const owner = window.prompt('输入新的 owner 账号 ID（留空表示解绑）', current ?? '')
    if (owner === null) return
    const reason = window.prompt('请输入变更原因')
    if (!reason?.trim()) return
    if (!window.confirm('确认变更节点归属？换绑会清除原远程授权并要求重新本机同意。')) return
    try {
      await api.setHarnessOwner(id, {
        owner_account_id: owner.trim() || null,
        reason: reason.trim(),
      })
      toast.success('节点归属已更新')
      await refresh()
    } catch (error) {
      toast.error(error instanceof Error ? error.message : '操作失败')
    }
  }

  const revokeClient = async (id: string) => {
    const reason = window.prompt('请输入撤销该登录客户端的原因')
    if (!reason?.trim()) return
    if (!window.confirm('确认撤销该客户端及其全部登录会话与数据流？')) return
    try {
      await api.revokeClient(id, reason.trim())
      toast.success('客户端已撤销')
      await refresh()
    } catch (error) {
      toast.error(error instanceof Error ? error.message : '操作失败')
    }
  }

  return (
    <div className="flex flex-col gap-5">
      <PageHeader title="设备管理" description="Harness 节点远程访问、归属与登录客户端安装管理。" />

      <Card>
        <CardHeader>
          <CardTitle>中继总开关</CardTitle>
        </CardHeader>
        <CardContent className="flex flex-col gap-4">
          <div className="flex items-center justify-between gap-4">
            <div>
              <Label htmlFor="relay-master-switch">允许公网远程访问</Label>
              <p className="mt-1 text-xs text-muted-foreground">
                打开后，已本机授权的节点可以分配 <code>https://chat-nodes.example.com/n/&lt;label&gt;</code> 地址，Web / 外网才能连上。关闭立即断开全部中继会话。
              </p>
            </div>
            <Switch
              id="relay-master-switch"
              checked={Boolean(settings.data?.enabled)}
              disabled={!settings.data || settingsBusy}
              onCheckedChange={(next) =>
                void saveSettings(
                  next,
                  parsePilotDraft(),
                  next ? '请输入开启中继的原因' : '请输入关闭中继的原因',
                )
              }
            />
          </div>
          <div className="flex flex-col gap-2">
            <Label htmlFor="relay-pilot-nodes">试点节点（可选）</Label>
            <Textarea
              id="relay-pilot-nodes"
              value={pilotDraft}
              disabled={settingsBusy}
              onChange={(event) => setPilotDraft(event.target.value)}
              placeholder="留空表示放行全部已授权节点。一行一个 harness_id。"
            />
            <div className="flex justify-end">
              <Button
                size="sm"
                variant="outline"
                disabled={!settings.data || settingsBusy}
                onClick={() =>
                  void saveSettings(
                    Boolean(settings.data?.enabled),
                    parsePilotDraft(),
                    '请输入更新试点名单的原因',
                  )
                }
              >
                保存试点名单
              </Button>
            </div>
          </div>
        </CardContent>
      </Card>

      <div className="flex flex-wrap items-center gap-2">
        <Button variant={tab === 'harnesses' ? 'default' : 'outline'} size="sm" onClick={() => setTab('harnesses')}>
          Harness 节点
        </Button>
        <Button variant={tab === 'clients' ? 'default' : 'outline'} size="sm" onClick={() => setTab('clients')}>
          登录客户端
        </Button>
        {tab === 'harnesses' ? (
          <Input
            className="max-w-xs"
            placeholder="搜索 harness id / 名称 / owner"
            value={search}
            onChange={(event) => setSearch(event.target.value)}
          />
        ) : (
          <Input
            className="max-w-xs"
            placeholder="按账号 user_id 过滤"
            value={userId}
            onChange={(event) => setUserId(event.target.value)}
          />
        )}
        <Button variant="outline" size="sm" onClick={() => void refresh()}>
          刷新
        </Button>
      </div>

      {tab === 'harnesses' ? (
        <Card>
          <CardHeader><CardTitle>Harness 节点（{harnesses.data?.harnesses.length ?? 0}）</CardTitle></CardHeader>
          <CardContent className="overflow-x-auto">
            <table className="w-full min-w-[860px] text-left text-sm">
              <thead className="text-xs text-muted-foreground">
                <tr>
                  <th className="py-2 pr-3">节点</th><th className="py-2 pr-3">Owner</th>
                  <th className="py-2 pr-3">在线</th><th className="py-2 pr-3">远程状态</th>
                  <th className="py-2 pr-3">地址</th><th className="py-2">操作</th>
                </tr>
              </thead>
              <tbody>
                {harnesses.data?.harnesses.map((item) => (
                  <tr key={item.id} className="border-t border-border/60">
                    <td className="py-2 pr-3"><div className="font-medium">{item.name}</div><code className="text-xs text-muted-foreground">{item.id}</code></td>
                    <td className="py-2 pr-3 text-xs">{item.owner_email ?? '—'}<div className="text-muted-foreground">{item.owner_account_id ?? '未绑定'}</div></td>
                    <td className="py-2 pr-3">{item.online ? <Badge>在线</Badge> : <Badge variant="secondary">离线</Badge>}</td>
                    <td className="py-2 pr-3"><Badge variant={item.relay.status === 'ready' ? 'default' : 'secondary'}>{item.relay.status}</Badge>{item.relay.reason_code ? <div className="text-xs text-muted-foreground">{item.relay.reason_code}</div> : null}</td>
                    <td className="py-2 pr-3 text-xs">{item.relay.public_origin ?? '—'}<div className="text-muted-foreground">epoch {item.relay_policy_epoch}</div></td>
                    <td className="py-2">
                      <div className="flex flex-wrap gap-1">
                        {item.owner_account_id ? (
                          item.relay.status === 'revoked' ? (
                            <Button size="sm" variant="outline" onClick={() => void relayPolicy(item.id, 'approve', item.relay_policy_epoch)}>批准</Button>
                          ) : (
                            <Button size="sm" variant="destructive" onClick={() => void relayPolicy(item.id, 'revoke', item.relay_policy_epoch)}>撤销中继</Button>
                          )
                        ) : null}
                        <Button size="sm" variant="outline" onClick={() => void setOwner(item.id, item.owner_account_id)}>变更归属</Button>
                      </div>
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          </CardContent>
        </Card>
      ) : (
        <Card>
          <CardHeader><CardTitle>登录客户端（{clients.data?.clients.length ?? 0}）</CardTitle></CardHeader>
          <CardContent className="overflow-x-auto">
            <table className="w-full min-w-[820px] text-left text-sm">
              <thead className="text-xs text-muted-foreground">
                <tr>
                  <th className="py-2 pr-3">安装</th><th className="py-2 pr-3">账号</th>
                  <th className="py-2 pr-3">类型</th><th className="py-2 pr-3">活跃会话</th>
                  <th className="py-2 pr-3">状态</th><th className="py-2">操作</th>
                </tr>
              </thead>
              <tbody>
                {clients.data?.clients.map((client) => (
                  <tr key={client.id} className="border-t border-border/60">
                    <td className="py-2 pr-3 text-xs"><code>{client.id}</code><div className="text-muted-foreground">{client.label ?? '—'}</div></td>
                    <td className="py-2 pr-3 text-xs">{client.email}<div className="text-muted-foreground">{client.user_id}</div></td>
                    <td className="py-2 pr-3">{client.client_kind}</td>
                    <td className="py-2 pr-3">{client.active_sessions}</td>
                    <td className="py-2 pr-3">{client.revoked_at ? <Badge variant="destructive">已撤销</Badge> : client.banned ? <Badge variant="destructive">已封禁</Badge> : <Badge variant="secondary">正常</Badge>}</td>
                    <td className="py-2">
                      <Button size="sm" variant="destructive" disabled={Boolean(client.revoked_at)} onClick={() => void revokeClient(client.id)}>撤销</Button>
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          </CardContent>
        </Card>
      )}
    </div>
  )
}
