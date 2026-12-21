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
import { validateBanForm } from '@/lib/adminLogic'

export const Route = createFileRoute('/_app/bans')({
  component: BansPage,
})

function BansPage() {
  const queryClient = useQueryClient()
  const [subjectType, setSubjectType] = useState('user')
  const [subjectId, setSubjectId] = useState('')
  const [scope, setScope] = useState('remote')
  const [reason, setReason] = useState('')
  const [expiresAt, setExpiresAt] = useState('')
  const [activeOnly, setActiveOnly] = useState(true)

  const bans = useQuery({
    queryKey: ['admin-bans', activeOnly],
    queryFn: () => api.bans({ active: activeOnly }),
  })

  const createBan = async () => {
    const form = {
      subject_type: subjectType,
      subject_id: subjectId,
      scope,
      reason,
      expires_at: expiresAt,
    }
    const invalid = validateBanForm(form)
    if (invalid) {
      toast.error(invalid)
      return
    }
    if (!window.confirm('确认创建黑名单？封禁立即生效并断开相关会话与数据流。')) return
    try {
      await api.createBan({
        subject_type: subjectType,
        subject_id: subjectId.trim(),
        scope,
        reason: reason.trim(),
        ...(expiresAt.trim() ? { expires_at: expiresAt.trim() } : {}),
      })
      setSubjectId('')
      setReason('')
      setExpiresAt('')
      toast.success('黑名单已创建')
      await queryClient.invalidateQueries({ queryKey: ['admin-bans'] })
    } catch (error) {
      toast.error(error instanceof Error ? error.message : '操作失败')
    }
  }

  const lift = async (id: string) => {
    const liftReason = window.prompt('请输入解除封禁的原因')
    if (!liftReason?.trim()) return
    try {
      await api.liftBan(id, liftReason.trim())
      toast.success('已解除封禁（旧凭据不会复活）')
      await queryClient.invalidateQueries({ queryKey: ['admin-bans'] })
    } catch (error) {
      toast.error(error instanceof Error ? error.message : '操作失败')
    }
  }

  return (
    <div className="flex flex-col gap-5">
      <PageHeader title="黑名单" description="用户（全账号或仅远程）、Harness 节点与登录客户端封禁；实时生效，解除不复活旧凭据。" />
      <Card>
        <CardHeader><CardTitle>新建封禁</CardTitle></CardHeader>
        <CardContent className="flex flex-wrap gap-2">
          <select className="h-9 rounded-md border border-input bg-background px-2 text-sm" value={subjectType} onChange={(e) => setSubjectType(e.target.value)}>
            <option value="user">用户</option><option value="harness">Harness</option><option value="client">登录客户端</option>
          </select>
          <Input className="max-w-xs" placeholder="主体 ID" value={subjectId} onChange={(e) => setSubjectId(e.target.value)} />
          <select className="h-9 rounded-md border border-input bg-background px-2 text-sm" value={scope} onChange={(e) => setScope(e.target.value)}>
            <option value="remote">仅远程访问</option><option value="all">全账号禁用</option>
          </select>
          <Input className="max-w-xs" placeholder="原因（必填）" value={reason} onChange={(e) => setReason(e.target.value)} />
          <Input className="max-w-xs" placeholder="到期时间 RFC3339（可选）" value={expiresAt} onChange={(e) => setExpiresAt(e.target.value)} />
          <Button onClick={() => void createBan()}>创建</Button>
        </CardContent>
      </Card>
      <Card>
        <CardHeader className="flex-row items-center justify-between">
          <CardTitle>记录</CardTitle>
          <Button size="sm" variant="outline" onClick={() => setActiveOnly((value) => !value)}>
            {activeOnly ? '仅看生效中' : '查看全部'}
          </Button>
        </CardHeader>
        <CardContent className="overflow-x-auto">
          <table className="w-full min-w-[820px] text-left text-sm">
            <thead className="text-xs text-muted-foreground">
              <tr><th className="py-2 pr-3">主体</th><th className="py-2 pr-3">范围</th><th className="py-2 pr-3">原因</th><th className="py-2 pr-3">时间</th><th className="py-2">操作</th></tr>
            </thead>
            <tbody>
              {bans.data?.bans.map((ban) => (
                <tr key={ban.id} className="border-t border-border/60">
                  <td className="py-2 pr-3 text-xs"><Badge variant="outline">{ban.subject_type}</Badge> <code>{ban.subject_id}</code></td>
                  <td className="py-2 pr-3">{ban.scope === 'all' ? '全部' : '仅远程'}</td>
                  <td className="py-2 pr-3 text-xs">{ban.reason}</td>
                  <td className="py-2 pr-3 text-xs">{ban.created_at}<div className="text-muted-foreground">到期 {ban.expires_at ?? '永久'}{ban.lifted_at ? ` · 已解除 ${ban.lifted_at}` : ''}</div></td>
                  <td className="py-2">{ban.lifted_at ? <Badge variant="secondary">已解除</Badge> : <Button size="sm" variant="outline" onClick={() => void lift(ban.id)}>解除</Button>}</td>
                </tr>
              ))}
            </tbody>
          </table>
        </CardContent>
      </Card>
    </div>
  )
}
