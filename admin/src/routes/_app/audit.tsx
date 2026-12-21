import { useQuery } from '@tanstack/react-query'
import { createFileRoute } from '@tanstack/react-router'
import { useState } from 'react'

import { PageHeader } from '@/components/page-header'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Card, CardContent, CardHeader, CardTitle } from '@/components/ui/card'
import { Input } from '@/components/ui/input'
import { api } from '@/lib/api'

export const Route = createFileRoute('/_app/audit')({
  component: AuditPage,
})

function AuditPage() {
  const [action, setAction] = useState('')
  const [targetType, setTargetType] = useState('')
  const [applied, setApplied] = useState({ action: '', targetType: '' })
  const logs = useQuery({
    queryKey: ['admin-audit', applied],
    queryFn: () => api.audit({
      action: applied.action || undefined,
      target_type: applied.targetType || undefined,
      limit: 200,
    }),
  })
  return (
    <div className="flex flex-col gap-5">
      <PageHeader title="审计日志" description="管理写操作的脱敏审计：操作者、动作、对象、结果与关联 ID；不含密钥、票据、Cookie 或内容。" />
      <div className="flex flex-wrap gap-2">
        <Input className="max-w-xs" placeholder="动作（如 policy.update）" value={action} onChange={(e) => setAction(e.target.value)} />
        <Input className="max-w-xs" placeholder="对象类型" value={targetType} onChange={(e) => setTargetType(e.target.value)} />
        <Button onClick={() => setApplied({ action, targetType })}>筛选</Button>
      </div>
      <Card>
        <CardHeader><CardTitle>记录（{logs.data?.logs.length ?? 0}）</CardTitle></CardHeader>
        <CardContent className="overflow-x-auto">
          <table className="w-full min-w-[820px] text-left text-sm">
            <thead className="text-xs text-muted-foreground">
              <tr><th className="py-2 pr-3">时间</th><th className="py-2 pr-3">操作者</th><th className="py-2 pr-3">动作</th><th className="py-2 pr-3">对象</th><th className="py-2 pr-3">摘要</th><th className="py-2">结果</th></tr>
            </thead>
            <tbody>
              {logs.data?.logs.map((log) => (
                <tr key={log.id} className="border-t border-border/60">
                  <td className="py-2 pr-3 text-xs">{log.created_at}</td>
                  <td className="py-2 pr-3 text-xs">{log.actor_user_id ?? '—'}</td>
                  <td className="py-2 pr-3 text-xs"><code>{log.action}</code></td>
                  <td className="py-2 pr-3 text-xs">{log.target_type}<div className="text-muted-foreground">{log.target_id ?? '—'}</div></td>
                  <td className="py-2 pr-3 text-xs">{log.summary}<div className="text-muted-foreground">{log.correlation_id}</div></td>
                  <td className="py-2"><Badge variant={log.outcome === 'ok' ? 'default' : 'destructive'}>{log.outcome}</Badge></td>
                </tr>
              ))}
            </tbody>
          </table>
        </CardContent>
      </Card>
    </div>
  )
}
