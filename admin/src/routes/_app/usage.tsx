import { useQuery } from '@tanstack/react-query'
import { createFileRoute } from '@tanstack/react-router'
import { useState } from 'react'

import { PageHeader } from '@/components/page-header'
import { Card, CardContent, CardHeader, CardTitle } from '@/components/ui/card'
import { Input } from '@/components/ui/input'
import { Button } from '@/components/ui/button'
import { api } from '@/lib/api'
import { formatBytes } from '@/lib/adminLogic'

export const Route = createFileRoute('/_app/usage')({
  component: UsagePage,
})

function UsagePage() {
  const [from, setFrom] = useState('')
  const [to, setTo] = useState('')
  const [groupBy, setGroupBy] = useState('day')
  const [applied, setApplied] = useState({ from: '', to: '', groupBy: 'day' })

  const usage = useQuery({
    queryKey: ['admin-usage', applied],
    queryFn: () =>
      api.usage({
        from: applied.from || undefined,
        to: applied.to || undefined,
        group_by: applied.groupBy,
        limit: 200,
      }),
    refetchInterval: 10000,
  })

  return (
    <div className="flex flex-col gap-5">
      <PageHeader title="流量统计" description="按访问者、Harness、安装与 UTC 日期汇总的业务正文载荷；不含 TLS/控制帧/预检，非运营商账单。" />
      <div className="flex flex-wrap items-end gap-2">
        <label className="text-xs text-muted-foreground">开始日期（YYYY-MM-DD）<Input value={from} onChange={(e) => setFrom(e.target.value)} placeholder="2026-01-01" /></label>
        <label className="text-xs text-muted-foreground">结束日期<Input value={to} onChange={(e) => setTo(e.target.value)} placeholder="2026-12-31" /></label>
        <label className="text-xs text-muted-foreground">分组
          <select className="block h-9 rounded-md border border-input bg-background px-2 text-sm" value={groupBy} onChange={(e) => setGroupBy(e.target.value)}>
            <option value="day">按日</option><option value="visitor">按访问者</option><option value="harness">按 Harness</option><option value="client">按客户端</option>
          </select>
        </label>
        <Button onClick={() => setApplied({ from, to, groupBy })}>查询</Button>
      </div>
      <div className="grid gap-3 sm:grid-cols-3">
        <Card><CardHeader><CardTitle>今日</CardTitle></CardHeader><CardContent className="text-sm">
          上传 {formatBytes(usage.data?.today_totals.upload_bytes ?? 0)}<br />下载 {formatBytes(usage.data?.today_totals.download_bytes ?? 0)}<br />请求 {(usage.data?.today_totals.requests ?? 0).toLocaleString()}
        </CardContent></Card>
        <Card><CardHeader><CardTitle>本月</CardTitle></CardHeader><CardContent className="text-sm">
          上传 {formatBytes(usage.data?.month_totals.upload_bytes ?? 0)}<br />下载 {formatBytes(usage.data?.month_totals.download_bytes ?? 0)}<br />请求 {(usage.data?.month_totals.requests ?? 0).toLocaleString()}
        </CardContent></Card>
        <Card><CardHeader><CardTitle>筛选合计</CardTitle></CardHeader><CardContent className="text-sm">
          上传 {formatBytes(usage.data?.totals.upload_bytes ?? 0)}<br />下载 {formatBytes(usage.data?.totals.download_bytes ?? 0)}<br />请求 {(usage.data?.totals.requests ?? 0).toLocaleString()}
        </CardContent></Card>
      </div>
      <Card>
        <CardHeader><CardTitle>分组明细（{usage.data?.group_by ?? groupBy}）</CardTitle></CardHeader>
        <CardContent className="overflow-x-auto">
          <table className="w-full min-w-[620px] text-left text-sm">
            <thead className="text-xs text-muted-foreground"><tr><th className="py-2 pr-3">维度</th><th className="py-2 pr-3">上传</th><th className="py-2 pr-3">下载</th><th className="py-2">请求</th></tr></thead>
            <tbody>
              {usage.data?.groups.map((group) => (
                <tr key={group.key} className="border-t border-border/60">
                  <td className="py-2 pr-3 text-xs">{group.key}</td>
                  <td className="py-2 pr-3">{formatBytes(group.upload_bytes)}</td>
                  <td className="py-2 pr-3">{formatBytes(group.download_bytes)}</td>
                  <td className="py-2">{group.requests.toLocaleString()}</td>
                </tr>
              ))}
            </tbody>
          </table>
        </CardContent>
      </Card>
      <Card>
        <CardHeader><CardTitle>计量健康</CardTitle></CardHeader>
        <CardContent><pre className="overflow-x-auto text-xs">{JSON.stringify(usage.data?.meter ?? {}, null, 2)}</pre></CardContent>
      </Card>
    </div>
  )
}
