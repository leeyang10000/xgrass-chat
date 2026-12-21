import { useQuery, useQueryClient } from '@tanstack/react-query'
import { createFileRoute } from '@tanstack/react-router'
import { toast } from 'sonner'

import { PageHeader } from '@/components/page-header'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Card, CardContent, CardHeader, CardTitle } from '@/components/ui/card'
import { api } from '@/lib/api'

export const Route = createFileRoute('/_app/relay-sessions')({
  component: RelaySessionsPage,
})

function RelaySessionsPage() {
  const queryClient = useQueryClient()
  const sessions = useQuery({
    queryKey: ['admin-relay-sessions'],
    queryFn: api.relaySessions,
    refetchInterval: 5000,
  })

  const endSession = async (id: string) => {
    const reason = window.prompt('请输入强制断开的原因')
    if (!reason?.trim()) return
    if (!window.confirm('确认立即结束该远程访问会话并断开其全部数据流？')) return
    try {
      await api.endRelaySession(id, reason.trim())
      toast.success('会话已结束')
      await queryClient.invalidateQueries({ queryKey: ['admin-relay-sessions'] })
    } catch (error) {
      toast.error(error instanceof Error ? error.message : '操作失败')
    }
  }

  return (
    <div className="flex flex-col gap-5">
      <PageHeader title="远程会话" description="实时远程访问逻辑会话与最近历史记录；断开后需重新打开。" />
      <Card>
        <CardHeader><CardTitle>活跃会话（{sessions.data?.active.length ?? 0}）</CardTitle></CardHeader>
        <CardContent className="overflow-x-auto">
          <table className="w-full min-w-[860px] text-left text-sm">
            <thead className="text-xs text-muted-foreground">
              <tr>
                <th className="py-2 pr-3">会话</th><th className="py-2 pr-3">访问者</th>
                <th className="py-2 pr-3">节点/Key</th><th className="py-2 pr-3">客户端/Origin</th>
                <th className="py-2 pr-3">到期</th><th className="py-2">操作</th>
              </tr>
            </thead>
            <tbody>
              {sessions.data?.active.map((item) => (
                <tr key={item.id} className="border-t border-border/60">
                  <td className="py-2 pr-3 text-xs"><code>{item.id}</code><div className="text-muted-foreground">{item.generation ? `gen ${item.generation}` : ''}</div></td>
                  <td className="py-2 pr-3 text-xs">{item.user_id}</td>
                  <td className="py-2 pr-3 text-xs">{item.harness_id}<div className="text-muted-foreground">{item.key_id}</div></td>
                  <td className="py-2 pr-3 text-xs">{item.client_id}<div className="text-muted-foreground">{item.origin}</div></td>
                  <td className="py-2 pr-3 text-xs">{item.expires_at ?? '—'}<div className="text-muted-foreground">续期 {item.renew_after ?? '—'}</div></td>
                  <td className="py-2"><Button size="sm" variant="destructive" onClick={() => void endSession(item.id)}>断开</Button></td>
                </tr>
              ))}
              {!sessions.data?.active.length ? <tr><td className="py-4 text-muted-foreground" colSpan={6}>暂无活跃会话</td></tr> : null}
            </tbody>
          </table>
        </CardContent>
      </Card>
      <Card>
        <CardHeader><CardTitle>最近会话</CardTitle></CardHeader>
        <CardContent className="overflow-x-auto">
          <table className="w-full min-w-[760px] text-left text-sm">
            <thead className="text-xs text-muted-foreground">
              <tr><th className="py-2 pr-3">会话</th><th className="py-2 pr-3">访问者</th><th className="py-2 pr-3">节点/Key</th><th className="py-2 pr-3">状态</th><th className="py-2">时间</th></tr>
            </thead>
            <tbody>
              {sessions.data?.recent.map((item) => (
                <tr key={item.id} className="border-t border-border/60">
                  <td className="py-2 pr-3 text-xs"><code>{item.id}</code></td>
                  <td className="py-2 pr-3 text-xs">{item.user_id}</td>
                  <td className="py-2 pr-3 text-xs">{item.harness_id}<div className="text-muted-foreground">{item.key_id}</div></td>
                  <td className="py-2 pr-3"><Badge variant={item.status === 'active' ? 'default' : 'secondary'}>{item.status}</Badge></td>
                  <td className="py-2 text-xs">{item.created_at ?? '—'}<div className="text-muted-foreground">{item.ended_at ?? ''}</div></td>
                </tr>
              ))}
            </tbody>
          </table>
        </CardContent>
      </Card>
    </div>
  )
}
