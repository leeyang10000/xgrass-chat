import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { createFileRoute } from '@tanstack/react-router'
import type { ColumnDef } from '@tanstack/react-table'
import {
  Ban,
  CheckCircle2,
  LoaderCircle,
  Search,
  ShieldCheck,
  UserRound,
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
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from '@/components/ui/select'
import { ApiError, api } from '@/lib/api'
import type { AdminUser } from '@/lib/types'
import { cn, formatDateTime } from '@/lib/utils'

export const Route = createFileRoute('/_app/users')({
  component: UsersPage,
})

const PAGE_SIZE = 20

function UsersPage() {
  const queryClient = useQueryClient()
  const [keyword, setKeyword] = useState('')
  const [search, setSearch] = useState('')
  const [status, setStatus] = useState<'all' | 'active' | 'disabled'>('all')
  const [page, setPage] = useState(1)
  const [sort, setSort] = useState<string | undefined>(undefined)
  const [dir, setDir] = useState<SortDir | undefined>(undefined)
  const [selected, setSelected] = useState<AdminUser | null>(null)

  useEffect(() => {
    const timer = window.setTimeout(() => {
      setSearch(keyword.trim())
      setPage(1)
    }, 250)
    return () => window.clearTimeout(timer)
  }, [keyword])

  const { data, isLoading } = useQuery({
    queryKey: ['users', { search, status, page }],
    queryFn: () =>
      api.users({
        search,
        status: status === 'all' ? null : status,
        page,
        page_size: PAGE_SIZE,
      }),
  })

  const sorted = useMemo(() => {
    const list = [...(data?.users ?? [])]
    if (!sort) return list
    const direction = dir === 'desc' ? -1 : 1
    const value = (user: AdminUser): string => {
      switch (sort) {
        case 'email':
          return user.email
        case 'role':
          return user.role
        case 'status':
          return user.disabled_at ? '1' : '0'
        case 'created_at':
          return user.created_at
        default:
          return user.created_at
      }
    }
    return list.sort((a, b) => value(a).localeCompare(value(b)) * direction)
  }, [data?.users, sort, dir])

  const columns = useMemo<ColumnDef<AdminUser, unknown>[]>(
    () => [
      {
        id: 'user',
        header: '用户',
        meta: { sortKey: 'email' },
        cell: ({ row }) => {
          const user = row.original
          return (
            <div className="flex flex-col">
              <span className="text-sm font-medium">{user.email}</span>
              <span className="font-mono text-[11px] text-muted-foreground">
                {user.id}
              </span>
            </div>
          )
        },
      },
      {
        accessorKey: 'role',
        header: '角色',
        meta: { sortKey: 'role' },
        cell: ({ row }) => (
          <Badge variant={row.original.role === 'admin' ? 'default' : 'secondary'}>
            {row.original.role === 'admin' ? '管理员' : '普通用户'}
          </Badge>
        ),
      },
      {
        id: 'status',
        header: '状态',
        meta: { sortKey: 'status' },
        cell: ({ row }) =>
          row.original.disabled_at ? (
            <Badge variant="destructive">已禁用</Badge>
          ) : (
            <Badge variant="success">正常</Badge>
          ),
      },
      {
        accessorKey: 'invite_code',
        header: '注册邀请码',
        cell: ({ row }) =>
          row.original.invite_code ? (
            <span className="font-mono text-xs">{row.original.invite_code}</span>
          ) : (
            <span className="text-xs text-muted-foreground">—（CLI 创建）</span>
          ),
      },
      {
        accessorKey: 'created_at',
        header: '注册时间',
        meta: { sortKey: 'created_at' },
        cell: ({ row }) => (
          <span className="text-xs text-muted-foreground">
            {formatDateTime(row.original.created_at)}
          </span>
        ),
      },
    ],
    [],
  )

  return (
    <div className="flex flex-col gap-5">
      <PageHeader
        title="用户"
        description="搜索账号，查看注册时使用的邀请码，禁用/启用账号并调整管理员角色。"
      />

      <DataTable
        columns={columns}
        data={sorted}
        total={data?.total ?? 0}
        page={page}
        pageSize={PAGE_SIZE}
        loading={isLoading}
        sort={sort}
        dir={dir}
        onSortChange={(nextSort, nextDir) => {
          setSort(nextSort)
          setDir(nextDir)
        }}
        onPageChange={setPage}
        onRowClick={(user) => setSelected(user)}
        renderCard={(user) => (
          <div className="flex flex-col gap-2">
            <div className="flex items-center justify-between gap-2">
              <div className="min-w-0">
                <p className="truncate text-sm font-medium">{user.email}</p>
                <p className="truncate font-mono text-[11px] text-muted-foreground">
                  {user.id}
                </p>
              </div>
              <Badge variant={user.disabled_at ? 'destructive' : 'success'}>
                {user.disabled_at ? '已禁用' : '正常'}
              </Badge>
            </div>
            <div className="flex flex-wrap items-center gap-x-3 gap-y-1 text-[11px] text-muted-foreground">
              <span>{user.role === 'admin' ? '管理员' : '普通用户'}</span>
              {user.invite_code ? (
                <span className="font-mono">邀请码 {user.invite_code}</span>
              ) : null}
              <span>注册于 {formatDateTime(user.created_at)}</span>
            </div>
          </div>
        )}
        toolbar={
          <>
            <div className="flex w-full flex-1 flex-col gap-2 md:flex-row md:flex-wrap md:items-center">
              <div className="relative w-full md:max-w-xs">
                <Search className="pointer-events-none absolute top-1/2 left-3 size-4 -translate-y-1/2 text-muted-foreground" />
                <Input
                  value={keyword}
                  onChange={(event) => setKeyword(event.target.value)}
                  placeholder="搜索邮箱、用户 ID 或邀请码"
                  className="pl-9"
                />
              </div>
              <Select
                value={status}
                onValueChange={(value) => {
                  setStatus(value === 'active' || value === 'disabled' ? value : 'all')
                  setPage(1)
                }}
              >
                <SelectTrigger className="w-full md:w-36">
                  <SelectValue />
                </SelectTrigger>
                <SelectContent>
                  <SelectItem value="all">全部状态</SelectItem>
                  <SelectItem value="active">正常</SelectItem>
                  <SelectItem value="disabled">已禁用</SelectItem>
                </SelectContent>
              </Select>
            </div>
            <p className="text-xs text-muted-foreground">
              共 {data?.total ?? 0} 位用户
            </p>
          </>
        }
      />

      <UserDialog
        user={selected}
        onOpenChange={(open) => {
          if (!open) setSelected(null)
        }}
        onUpdated={(user) => {
          setSelected((current) => (current?.id === user.id ? user : current))
          void queryClient.invalidateQueries({ queryKey: ['users'] })
          void queryClient.invalidateQueries({ queryKey: ['stats'] })
        }}
      />
    </div>
  )
}

function UserDialog({
  user,
  onOpenChange,
  onUpdated,
}: {
  user: AdminUser | null
  onOpenChange: (open: boolean) => void
  onUpdated: (user: AdminUser) => void
}) {
  const [role, setRole] = useState<'user' | 'admin'>('user')
  const [pending, setPending] = useState<'role' | 'disabled' | null>(null)

  useEffect(() => {
    if (!user) return
    setRole(user.role === 'admin' ? 'admin' : 'user')
    setPending(null)
  }, [user])

  const mutation = useMutation({
    mutationFn: (body: { role?: 'user' | 'admin'; disabled?: boolean }) =>
      api.updateUser(user!.id, body),
    onSuccess: (updated, body) => {
      toast.success(
        body.disabled === true
          ? '账号已禁用，现有会话已撤销'
          : body.disabled === false
            ? '账号已启用'
            : '角色已更新',
      )
      onUpdated(updated)
    },
    onError: (error) => {
      setRole(user!.role === 'admin' ? 'admin' : 'user')
      toast.error(error instanceof ApiError ? error.message : '更新失败')
    },
    onSettled: () => setPending(null),
  })

  if (!user) return null
  const disabled = Boolean(user.disabled_at)

  return (
    <ResponsiveDialog open={Boolean(user)} onOpenChange={onOpenChange}>
      <ResponsiveDialogContent>
        <ResponsiveDialogHeader>
          <ResponsiveDialogTitle className="flex items-center gap-2 break-all">
            <UserRound className="size-4 shrink-0 text-primary" />
            {user.email}
          </ResponsiveDialogTitle>
          <ResponsiveDialogDescription>
            注册于 {formatDateTime(user.created_at)}
            {user.invite_code ? ` · 邀请码 ${user.invite_code}` : ' · CLI 创建'}
          </ResponsiveDialogDescription>
        </ResponsiveDialogHeader>

        <ResponsiveDialogBody>
          <div className="grid grid-cols-2 gap-3 rounded-lg bg-muted/50 p-3 text-sm">
            <div>
              <p className="text-xs text-muted-foreground">用户 ID</p>
              <p className="break-all font-mono text-xs">{user.id}</p>
            </div>
            <div>
              <p className="text-xs text-muted-foreground">当前状态</p>
              <p className="flex items-center gap-1.5 text-sm font-medium">
                {disabled ? (
                  <>
                    <Ban className="size-4 text-destructive" /> 已禁用
                  </>
                ) : (
                  <>
                    <CheckCircle2 className="size-4 text-emerald-600" /> 正常
                  </>
                )}
              </p>
            </div>
          </div>

          <div className="flex flex-col gap-2">
            <Label htmlFor="user-role">账号角色</Label>
            <Select
              value={role}
              onValueChange={(value) => {
                const next = value === 'admin' ? 'admin' : 'user'
                setRole(next)
                if (next === user.role) return
                setPending('role')
                mutation.mutate({ role: next })
              }}
              disabled={pending !== null}
            >
              <SelectTrigger id="user-role">
                <SelectValue />
              </SelectTrigger>
              <SelectContent>
                <SelectItem value="user">普通用户</SelectItem>
                <SelectItem value="admin">管理员</SelectItem>
              </SelectContent>
            </Select>
            <p className="text-xs text-muted-foreground">
              管理员可访问 chat-admin.example.com 管理后台；不能禁用或降级自己的账号。
            </p>
          </div>

          <div
            className={cn(
              'flex items-center justify-between gap-3 rounded-lg border px-3 py-2.5',
              disabled
                ? 'border-destructive/30 bg-destructive/5'
                : 'border-border/70',
            )}
          >
            <div>
              <p className="flex items-center gap-1.5 text-sm font-medium">
                <ShieldCheck className="size-4 text-muted-foreground" />
                {disabled ? '账号已禁用' : '账号正常'}
              </p>
              <p className="text-xs text-muted-foreground">
                {disabled
                  ? '启用后该账号可重新登录；旧会话不会恢复。'
                  : '禁用会立即撤销该账号的全部会话并禁止登录。'}
              </p>
            </div>
            <Button
              type="button"
              variant={disabled ? 'default' : 'destructive'}
              disabled={pending !== null}
              onClick={() => {
                const nextDisabled = !disabled
                if (
                  nextDisabled &&
                  !window.confirm(`禁用 ${user.email} 并撤销其全部会话？`)
                ) {
                  return
                }
                setPending('disabled')
                mutation.mutate({ disabled: nextDisabled })
              }}
            >
              {pending === 'disabled' && <LoaderCircle className="animate-spin" />}
              {disabled ? '启用账号' : '禁用账号'}
            </Button>
          </div>
        </ResponsiveDialogBody>

        <ResponsiveDialogFooter>
          <Button variant="outline" onClick={() => onOpenChange(false)}>
            关闭
          </Button>
        </ResponsiveDialogFooter>
      </ResponsiveDialogContent>
    </ResponsiveDialog>
  )
}
