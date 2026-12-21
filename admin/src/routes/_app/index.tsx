import { useQuery } from '@tanstack/react-query'
import { createFileRoute, Link } from '@tanstack/react-router'
import {
  Activity,
  ArrowRight,
  CheckCircle2,
  Gift,
  KeyRound,
  Server,
  Ticket,
  UserPlus,
  UserX,
  UsersRound,
} from 'lucide-react'
import type { ComponentType } from 'react'

import { PageHeader } from '@/components/page-header'
import { Button } from '@/components/ui/button'
import { Card, CardContent } from '@/components/ui/card'
import { Skeleton } from '@/components/ui/skeleton'
import { api } from '@/lib/api'
import { cn } from '@/lib/utils'

export const Route = createFileRoute('/_app/')({
  component: OverviewPage,
})

function OverviewPage() {
  const { data, isLoading } = useQuery({
    queryKey: ['stats'],
    queryFn: api.stats,
  })
  const relay = useQuery({
    queryKey: ['relay-overview'],
    queryFn: api.relayOverview,
  })

  return (
    <div className="flex flex-col gap-5">
      <PageHeader
        title="总览"
        description="Xgrass Chat 控制面运行概况：账号、会话、节点与邀请码。"
        actions={
          <>
            <Button variant="outline" size="sm" asChild>
              <Link to="/users">
                <UsersRound />
                管理用户
              </Link>
            </Button>
            <Button size="sm" asChild>
              <Link to="/invites">
                <Gift />
                邀请码
              </Link>
            </Button>
          </>
        }
      />

      <div className="grid gap-3 sm:grid-cols-2 xl:grid-cols-4">
        <StatCard
          label="注册用户"
          value={data?.users_total}
          hint={`近 7 天新增 ${data?.users_7d ?? 0} 人`}
          icon={UsersRound}
          loading={isLoading}
          to="/users"
        />
        <StatCard
          label="近 30 天新增"
          value={data?.users_30d}
          hint="按注册时间统计"
          icon={UserPlus}
          tone="blue"
          loading={isLoading}
          to="/users"
        />
        <StatCard
          label="已禁用账号"
          value={data?.users_disabled}
          hint="禁用后无法登录，会话已撤销"
          icon={UserX}
          tone="danger"
          loading={isLoading}
          to="/users"
        />
        <StatCard
          label="活跃会话"
          value={data?.sessions_active}
          hint="未撤销且未过期的 Web 会话"
          icon={Activity}
          tone="violet"
          loading={isLoading}
        />
      </div>

      <div className="grid gap-3 sm:grid-cols-2 xl:grid-cols-4">
        <StatCard
          label="已登记节点"
          value={data?.harnesses}
          hint="通过 Harness enroll 登记的节点"
          icon={Server}
          tone="blue"
          loading={isLoading}
        />
        <StatCard
          label="已认领 Key"
          value={data?.claimed_keys}
          hint="账号已认领且仍有效的节点 key"
          icon={KeyRound}
          tone="amber"
          loading={isLoading}
        />
        <StatCard
          label="邀请码已发放"
          value={data?.invites_issued}
          hint={`累计使用 ${data?.invites_used ?? 0} 次`}
          icon={Ticket}
          tone="leaf"
          loading={isLoading}
          to="/invites"
        />
        <StatCard
          label="邀请码剩余可用"
          value={data?.invites_remaining}
          hint="未撤销、未过期邀请码的剩余次数"
          icon={CheckCircle2}
          tone="violet"
          loading={isLoading}
          to="/invites"
        />
      </div>

      <div className="grid gap-3 sm:grid-cols-2 xl:grid-cols-4">
        <StatCard label="在线节点" value={relay.data?.online_harnesses} hint={`试点名单 ${relay.data?.pilot_node_count ?? 0} 个节点`} icon={Server} tone="blue" loading={relay.isLoading} to="/relay-devices" />
        <StatCard label="活跃数据流" value={relay.data?.active_streams} hint={`待配对 ${relay.data?.pending_streams ?? 0}`} icon={Activity} tone="violet" loading={relay.isLoading} to="/relay-sessions" />
        <StatCard label="远程访问会话" value={relay.data?.active_access_sessions} hint={`中继总开关：${relay.data?.relay_enabled ? '开启' : '关闭'}`} icon={KeyRound} tone="amber" loading={relay.isLoading} to="/relay-sessions" />
        <StatCard label="今日请求数" value={relay.data?.usage.today_totals.requests} hint={`今日上传/下载 ${(relay.data?.usage.today_totals.upload_bytes ?? 0).toLocaleString()} / ${(relay.data?.usage.today_totals.download_bytes ?? 0).toLocaleString()} 字节`} icon={Ticket} tone="leaf" loading={relay.isLoading} to="/usage" />
      </div>

      <div className="grid gap-3 sm:grid-cols-3">
        <QuickLink
          to="/invites"
          icon={Gift}
          title="邀请码"
          description="生成一次性或多次邀请码，复制并撤销"
        />
        <QuickLink
          to="/users"
          icon={UsersRound}
          title="用户"
          description="搜索账号、查看来源邀请码、禁用或调整角色"
        />
        <QuickLink
          to="/relay-devices"
          icon={Server}
          title="设备与远程访问"
          description="管理节点归属、远程访问撤销/重新批准与登录客户端"
        />
      </div>
    </div>
  )
}

function StatCard({
  label,
  value,
  hint,
  icon: Icon,
  tone = 'leaf',
  loading,
  to,
}: {
  label: string
  value?: number
  hint?: string
  icon: ComponentType<{ className?: string }>
  tone?: 'leaf' | 'blue' | 'amber' | 'violet' | 'danger'
  loading?: boolean
  to?: string
}) {
  const tones = {
    leaf: 'bg-leaf-soft text-primary',
    blue: 'bg-sky-500/12 text-sky-600 dark:text-sky-300',
    amber: 'bg-amber-500/12 text-amber-600 dark:text-amber-300',
    violet: 'bg-violet-500/12 text-violet-600 dark:text-violet-300',
    danger: 'bg-destructive/12 text-destructive',
  }
  const card = (
    <Card className="h-full gap-3 py-4 transition hover:border-primary/35 hover:shadow-sm">
      <CardContent className="flex items-start justify-between">
        <div className="flex flex-col gap-2">
          <p className="text-sm text-muted-foreground">{label}</p>
          {loading ? (
            <Skeleton className="h-8 w-20" />
          ) : (
            <p className="text-2xl font-semibold tracking-tight tabular-nums sm:text-3xl">
              {(value ?? 0).toLocaleString('zh-CN')}
            </p>
          )}
          {hint && <p className="text-xs text-muted-foreground">{hint}</p>}
        </div>
        <span
          className={cn(
            'flex size-9 shrink-0 items-center justify-center rounded-lg',
            tones[tone],
          )}
        >
          <Icon className="size-4.5" />
        </span>
      </CardContent>
    </Card>
  )
  if (!to) return card
  return (
    <Link to={to as never} className="block rounded-xl">
      {card}
    </Link>
  )
}

function QuickLink({
  to,
  icon: Icon,
  title,
  description,
}: {
  to: string
  icon: ComponentType<{ className?: string }>
  title: string
  description: string
}) {
  return (
    <Link
      to={to as never}
      className="group flex items-center gap-3 rounded-xl border border-border/80 bg-card p-4 transition hover:border-primary/40 hover:shadow-sm"
    >
      <span className="flex size-10 shrink-0 items-center justify-center rounded-lg bg-leaf-soft text-primary">
        <Icon className="size-5" />
      </span>
      <span className="min-w-0 flex-1">
        <span className="block text-sm font-medium">{title}</span>
        <span className="block truncate text-xs text-muted-foreground">
          {description}
        </span>
      </span>
      <ArrowRight className="size-4 shrink-0 text-muted-foreground transition group-hover:translate-x-0.5 group-hover:text-primary" />
    </Link>
  )
}
