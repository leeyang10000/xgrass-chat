import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { createFileRoute } from '@tanstack/react-router'
import type { ColumnDef } from '@tanstack/react-table'
import {
  Ban,
  Check,
  Copy,
  LoaderCircle,
  Plus,
  Search,
} from 'lucide-react'
import { useEffect, useMemo, useState } from 'react'
import { toast } from 'sonner'

import { DataTable, type SortDir } from '@/components/data-table'
import { PageHeader } from '@/components/page-header'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import {
  ResponsiveDialog,
  ResponsiveDialogBody,
  ResponsiveDialogContent,
  ResponsiveDialogDescription,
  ResponsiveDialogFooter,
  ResponsiveDialogHeader,
  ResponsiveDialogTitle,
} from '@/components/ui/responsive-dialog'
import { ApiError, api } from '@/lib/api'
import type { Invite } from '@/lib/types'
import { formatDateTime } from '@/lib/utils'

export const Route = createFileRoute('/_app/invites')({
  component: InvitesPage,
})

const PAGE_SIZE = 20

type InviteTone = 'success' | 'warning' | 'destructive' | 'muted'

function inviteState(invite: Invite): { label: string; variant: InviteTone } {
  if (invite.revoked_at) return { label: '已撤销', variant: 'destructive' }
  if (invite.expires_at && new Date(invite.expires_at).getTime() <= Date.now()) {
    return { label: '已过期', variant: 'warning' }
  }
  if (invite.used_count >= invite.max_uses) return { label: '已用尽', variant: 'muted' }
  return { label: '可用', variant: 'success' }
}

function copyText(text: string, message: string) {
  void navigator.clipboard
    .writeText(text)
    .then(() => toast.success(message))
    .catch(() => toast.error('复制失败，请手动选择复制'))
}

function InvitesPage() {
  const queryClient = useQueryClient()
  const [keyword, setKeyword] = useState('')
  const [search, setSearch] = useState('')
  const [page, setPage] = useState(1)
  const [sort, setSort] = useState<string | undefined>(undefined)
  const [dir, setDir] = useState<SortDir | undefined>(undefined)
  const [createOpen, setCreateOpen] = useState(false)
  const [revokingId, setRevokingId] = useState<string | null>(null)

  useEffect(() => {
    const timer = window.setTimeout(() => {
      setSearch(keyword.trim().toLowerCase())
      setPage(1)
    }, 250)
    return () => window.clearTimeout(timer)
  }, [keyword])

  const { data: invites = [], isLoading } = useQuery({
    queryKey: ['invites'],
    queryFn: api.invites,
  })

  const revokeMutation = useMutation({
    mutationFn: (id: string) => api.revokeInvite(id),
    onSuccess: () => {
      toast.success('邀请码已撤销')
      void queryClient.invalidateQueries({ queryKey: ['invites'] })
      void queryClient.invalidateQueries({ queryKey: ['stats'] })
    },
    onError: (error) =>
      toast.error(error instanceof ApiError ? error.message : '撤销失败'),
    onSettled: () => setRevokingId(null),
  })

  const filtered = useMemo(() => {
    const list = search
      ? invites.filter((invite) =>
          [invite.code, invite.note ?? '', invite.created_by ?? '']
            .join('\n')
            .toLowerCase()
            .includes(search),
        )
      : [...invites]
    if (!sort) return list
    const direction = dir === 'desc' ? -1 : 1
    const value = (invite: Invite): string | number => {
      switch (sort) {
        case 'code':
          return invite.code
        case 'used_count':
          return invite.used_count
        case 'max_uses':
          return invite.max_uses
        case 'created_at':
          return invite.created_at
        default:
          return invite.created_at
      }
    }
    return list.sort((left, right) => {
      const a = value(left)
      const b = value(right)
      if (a === b) return 0
      if (typeof a === 'number' && typeof b === 'number') return (a - b) * direction
      return String(a).localeCompare(String(b)) * direction
    })
  }, [invites, search, sort, dir])

  const pageCount = Math.max(1, Math.ceil(filtered.length / PAGE_SIZE))
  const safePage = Math.min(page, pageCount)
  const paged = filtered.slice((safePage - 1) * PAGE_SIZE, safePage * PAGE_SIZE)

  const columns = useMemo<ColumnDef<Invite, unknown>[]>(
    () => [
      {
        accessorKey: 'code',
        header: '邀请码',
        meta: { sortKey: 'code' },
        cell: ({ row }) => (
          <button
            type="button"
            onClick={() => copyText(row.original.code, '已复制邀请码')}
            className="inline-flex items-center gap-1.5 rounded-md border border-border bg-muted/40 px-2 py-0.5 font-mono text-xs transition hover:bg-accent"
            title="点击复制"
          >
            {row.original.code}
            <Copy className="size-3 text-muted-foreground" />
          </button>
        ),
      },
      {
        id: 'status',
        header: '状态',
        cell: ({ row }) => {
          const state = inviteState(row.original)
          return <Badge variant={state.variant}>{state.label}</Badge>
        },
      },
      {
        accessorKey: 'used_count',
        header: '使用次数',
        meta: { sortKey: 'used_count' },
        cell: ({ row }) => (
          <span className="text-sm tabular-nums">
            {row.original.used_count} / {row.original.max_uses}
          </span>
        ),
      },
      {
        accessorKey: 'note',
        header: '备注',
        cell: ({ row }) => (
          <span className="text-sm text-muted-foreground">
            {row.original.note || '—'}
          </span>
        ),
      },
      {
        accessorKey: 'expires_at',
        header: '过期时间',
        cell: ({ row }) =>
          row.original.expires_at ? (
            <span className="text-xs text-muted-foreground">
              {formatDateTime(row.original.expires_at)}
            </span>
          ) : (
            <span className="text-xs text-muted-foreground">永不过期</span>
          ),
      },
      {
        accessorKey: 'created_at',
        header: '创建时间',
        meta: { sortKey: 'created_at' },
        cell: ({ row }) => (
          <span className="text-xs text-muted-foreground">
            {formatDateTime(row.original.created_at)}
          </span>
        ),
      },
      {
        id: 'actions',
        header: '操作',
        cell: ({ row }) => {
          const invite = row.original
          const revoked = Boolean(invite.revoked_at)
          const busy = revokingId === invite.id
          return (
            <Button
              type="button"
              variant="outline"
              size="sm"
              disabled={revoked || busy}
              onClick={() => {
                if (!window.confirm(`撤销邀请码 ${invite.code}？撤销后无法再用于注册。`)) {
                  return
                }
                setRevokingId(invite.id)
                revokeMutation.mutate(invite.id)
              }}
            >
              {busy ? <LoaderCircle className="animate-spin" /> : <Ban />}
              撤销
            </Button>
          )
        },
      },
    ],
    [revokeMutation, revokingId],
  )

  return (
    <div className="flex flex-col gap-5">
      <PageHeader
        title="邀请码"
        description="注册为邀请制：生成邀请码并分发给用户，可限制次数、过期时间并随时撤销。"
        actions={
          <Button size="sm" onClick={() => setCreateOpen(true)}>
            <Plus />
            生成邀请码
          </Button>
        }
      />

      <DataTable
        columns={columns}
        data={paged}
        total={filtered.length}
        page={safePage}
        pageSize={PAGE_SIZE}
        loading={isLoading}
        sort={sort}
        dir={dir}
        onSortChange={(nextSort, nextDir) => {
          setSort(nextSort)
          setDir(nextDir)
          setPage(1)
        }}
        onPageChange={setPage}
        renderCard={(invite) => {
          const state = inviteState(invite)
          return (
            <div className="flex flex-col gap-2">
              <div className="flex items-center justify-between gap-2">
                <button
                  type="button"
                  onClick={(event) => {
                    event.stopPropagation()
                    copyText(invite.code, '已复制邀请码')
                  }}
                  className="inline-flex items-center gap-1.5 rounded-md border border-border bg-muted/40 px-2 py-1 font-mono text-xs transition active:bg-accent"
                >
                  {invite.code}
                  <Copy className="size-3 text-muted-foreground" />
                </button>
                <Badge variant={state.variant}>{state.label}</Badge>
              </div>
              <div className="flex flex-wrap items-center gap-x-3 gap-y-1 text-[11px] text-muted-foreground">
                <span>
                  已用 {invite.used_count} / {invite.max_uses}
                </span>
                {invite.note ? <span>备注 {invite.note}</span> : null}
              </div>
              <p className="text-[11px] text-muted-foreground">
                {invite.expires_at
                  ? `过期于 ${formatDateTime(invite.expires_at)}`
                  : `创建于 ${formatDateTime(invite.created_at)}`}
              </p>
            </div>
          )
        }}
        toolbar={
          <>
            <div className="relative w-full md:max-w-xs">
              <Search className="pointer-events-none absolute top-1/2 left-3 size-4 -translate-y-1/2 text-muted-foreground" />
              <Input
                value={keyword}
                onChange={(event) => setKeyword(event.target.value)}
                placeholder="搜索邀请码或备注"
                className="pl-9"
              />
            </div>
            <p className="text-xs text-muted-foreground">
              共 {filtered.length} 个邀请码
            </p>
          </>
        }
      />

      <CreateInviteDialog open={createOpen} onOpenChange={setCreateOpen} />
    </div>
  )
}

function CreateInviteDialog({
  open,
  onOpenChange,
}: {
  open: boolean
  onOpenChange: (open: boolean) => void
}) {
  const queryClient = useQueryClient()
  const [maxUses, setMaxUses] = useState('1')
  const [expiresAt, setExpiresAt] = useState('')
  const [note, setNote] = useState('')
  const [created, setCreated] = useState<Invite | null>(null)
  const [error, setError] = useState('')

  useEffect(() => {
    if (!open) return
    setMaxUses('1')
    setExpiresAt('')
    setNote('')
    setCreated(null)
    setError('')
  }, [open])

  const mutation = useMutation({
    mutationFn: (body: {
      max_uses: number
      expires_at?: string | null
      note?: string | null
    }) => api.createInvite(body),
    onSuccess: (invite) => {
      setCreated(invite)
      setError('')
      toast.success(`已生成邀请码 ${invite.code}`)
      void queryClient.invalidateQueries({ queryKey: ['invites'] })
      void queryClient.invalidateQueries({ queryKey: ['stats'] })
    },
    onError: (err) =>
      setError(err instanceof ApiError ? err.message : '生成失败'),
  })

  const submit = () => {
    const uses = Number.parseInt(maxUses.trim(), 10)
    if (!Number.isFinite(uses) || uses < 1 || uses > 1000) {
      setError('可用次数需为 1–1000 的整数')
      return
    }
    let expires: string | null = null
    if (expiresAt) {
      const date = new Date(expiresAt)
      if (Number.isNaN(date.getTime())) {
        setError('过期时间格式无效')
        return
      }
      expires = date.toISOString()
    }
    setError('')
    mutation.mutate({
      max_uses: uses,
      expires_at: expires,
      note: note.trim() || null,
    })
  }

  return (
    <ResponsiveDialog open={open} onOpenChange={onOpenChange}>
      <ResponsiveDialogContent>
        <ResponsiveDialogHeader>
          <ResponsiveDialogTitle>生成邀请码</ResponsiveDialogTitle>
          <ResponsiveDialogDescription>
            邀请码用于注册 Xgrass Chat。默认一次性使用，也可设置多次、过期时间与备注。
          </ResponsiveDialogDescription>
        </ResponsiveDialogHeader>

        <ResponsiveDialogBody>
          {created ? (
            <div className="flex flex-col gap-3">
              <p className="flex items-center gap-1.5 text-sm text-emerald-700 dark:text-emerald-300">
                <Check className="size-4" />
                邀请码已生成
              </p>
              <div className="flex items-center justify-between gap-2 rounded-lg border border-border bg-muted/40 p-3">
                <code className="font-mono text-base font-semibold">
                  {created.code}
                </code>
                <Button
                  type="button"
                  variant="outline"
                  size="sm"
                  onClick={() => copyText(created.code, '已复制邀请码')}
                >
                  <Copy />
                  复制
                </Button>
              </div>
              <p className="text-xs text-muted-foreground">
                可用 {created.max_uses} 次
                {created.expires_at
                  ? ` · 过期时间 ${formatDateTime(created.expires_at)}`
                  : ' · 永不过期'}
                {created.note ? ` · 备注 ${created.note}` : ''}
              </p>
            </div>
          ) : (
            <div className="flex flex-col gap-4">
              <div className="flex flex-col gap-2">
                <Label htmlFor="invite-max-uses">可用次数</Label>
                <Input
                  id="invite-max-uses"
                  type="number"
                  min={1}
                  max={1000}
                  value={maxUses}
                  onChange={(event) => setMaxUses(event.target.value)}
                />
              </div>
              <div className="flex flex-col gap-2">
                <Label htmlFor="invite-expires">过期时间（可选）</Label>
                <Input
                  id="invite-expires"
                  type="datetime-local"
                  value={expiresAt}
                  onChange={(event) => setExpiresAt(event.target.value)}
                />
              </div>
              <div className="flex flex-col gap-2">
                <Label htmlFor="invite-note">备注（可选）</Label>
                <Input
                  id="invite-note"
                  value={note}
                  maxLength={200}
                  placeholder="例如：发给某某"
                  onChange={(event) => setNote(event.target.value)}
                  onKeyDown={(event) => {
                    if (event.key === 'Enter') {
                      event.preventDefault()
                      submit()
                    }
                  }}
                />
              </div>
              {error && <p className="text-sm text-destructive">{error}</p>}
            </div>
          )}
        </ResponsiveDialogBody>

        <ResponsiveDialogFooter>
          {created ? (
            <Button onClick={() => onOpenChange(false)}>完成</Button>
          ) : (
            <>
              <Button
                variant="outline"
                disabled={mutation.isPending}
                onClick={() => onOpenChange(false)}
              >
                取消
              </Button>
              <Button onClick={submit} disabled={mutation.isPending}>
                {mutation.isPending && <LoaderCircle className="animate-spin" />}
                生成
              </Button>
            </>
          )}
        </ResponsiveDialogFooter>
      </ResponsiveDialogContent>
    </ResponsiveDialog>
  )
}
