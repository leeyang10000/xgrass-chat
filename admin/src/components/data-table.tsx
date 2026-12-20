import {
  flexRender,
  getCoreRowModel,
  useReactTable,
  type ColumnDef,
  type RowData,
} from '@tanstack/react-table'
import {
  ArrowDown,
  ArrowUp,
  ChevronLeft,
  ChevronRight,
  ChevronsUpDown,
  Inbox,
} from 'lucide-react'
import type { ReactNode } from 'react'

import { Button } from '@/components/ui/button'
import { Skeleton } from '@/components/ui/skeleton'
import {
  Table,
  TableBody,
  TableCell,
  TableHead,
  TableHeader,
  TableRow,
} from '@/components/ui/table'
import { cn } from '@/lib/utils'

declare module '@tanstack/react-table' {
  // eslint-disable-next-line @typescript-eslint/no-unused-vars
  interface ColumnMeta<TData extends RowData, TValue> {
    sortKey?: string
  }
}

export type SortDir = 'asc' | 'desc'

export type DataTableProps<T> = {
  columns: ColumnDef<T, unknown>[]
  data: T[]
  loading?: boolean
  total: number
  page: number
  pageSize: number
  onPageChange: (page: number) => void
  sort?: string
  dir?: SortDir
  onSortChange?: (sort?: string, dir?: SortDir) => void
  onRowClick?: (row: T) => void
  getRowId?: (row: T) => string
  emptyText?: ReactNode
  toolbar?: ReactNode
  className?: string
  /** 手机（<md）卡片模式的内容；桌面仍显示表格。 */
  renderCard?: (row: T) => ReactNode
}

function pageWindow(page: number, pageCount: number): number[] {
  if (pageCount <= 5) {
    return Array.from({ length: pageCount }, (_, index) => index + 1)
  }
  const start = Math.max(1, Math.min(page - 2, pageCount - 4))
  return Array.from({ length: 5 }, (_, index) => start + index)
}

export function DataTable<T>({
  columns,
  data,
  loading,
  total,
  page,
  pageSize,
  onPageChange,
  sort,
  dir,
  onSortChange,
  onRowClick,
  getRowId,
  emptyText,
  toolbar,
  className,
  renderCard,
}: DataTableProps<T>) {
  const table = useReactTable({
    data,
    columns,
    getCoreRowModel: getCoreRowModel(),
    getRowId: getRowId ? (row) => getRowId(row) : undefined,
  })
  const pageCount = Math.max(1, Math.ceil(total / pageSize))
  const pages = pageWindow(page, pageCount)

  function toggleSort(key: string) {
    if (!onSortChange) return
    if (sort !== key) {
      onSortChange(key, 'asc')
      return
    }
    if (dir === 'asc') {
      onSortChange(key, 'desc')
      return
    }
    onSortChange(undefined, undefined)
  }

  return (
    <div
      className={cn(
        'overflow-hidden rounded-xl border border-border/80 bg-card shadow-[0_1px_2px_rgba(26,58,32,0.04)]',
        className,
      )}
    >
      {toolbar && (
        <div className="flex flex-col gap-2.5 border-b border-border/70 p-3 md:gap-3 lg:flex-row lg:items-center lg:justify-between">
          {toolbar}
        </div>
      )}

      <div className="hidden md:block">
        <Table>
          <TableHeader>
            {table.getHeaderGroups().map((headerGroup) => (
              <TableRow key={headerGroup.id} className="hover:bg-transparent">
                {headerGroup.headers.map((header) => {
                  const sortKey = header.column.columnDef.meta?.sortKey
                  const active = Boolean(sortKey) && sort === sortKey
                  return (
                    <TableHead
                      key={header.id}
                      aria-sort={
                        active
                          ? dir === 'asc'
                            ? 'ascending'
                            : 'descending'
                          : undefined
                      }
                    >
                      {header.isPlaceholder ? null : sortKey && onSortChange ? (
                        <button
                          type="button"
                          onClick={() => toggleSort(sortKey)}
                          className={cn(
                            '-mx-1 inline-flex items-center gap-1 rounded px-1 py-0.5 text-left transition hover:text-foreground',
                            active && 'text-foreground',
                          )}
                        >
                          {flexRender(
                            header.column.columnDef.header,
                            header.getContext(),
                          )}
                          {active ? (
                            dir === 'asc' ? (
                              <ArrowUp className="size-3" />
                            ) : (
                              <ArrowDown className="size-3" />
                            )
                          ) : (
                            <ChevronsUpDown className="size-3 opacity-40" />
                          )}
                        </button>
                      ) : (
                        flexRender(
                          header.column.columnDef.header,
                          header.getContext(),
                        )
                      )}
                    </TableHead>
                  )
                })}
              </TableRow>
            ))}
          </TableHeader>
          <TableBody>
            {loading &&
              Array.from({ length: 6 }).map((_, index) => (
                <TableRow key={`skeleton-${index}`}>
                  {columns.map((_, cellIndex) => (
                    <TableCell key={`skeleton-${index}-${cellIndex}`}>
                      <Skeleton className="h-4 w-full max-w-40" />
                    </TableCell>
                  ))}
                </TableRow>
              ))}

            {!loading &&
              table.getRowModel().rows.map((row) => (
                <TableRow
                  key={row.id}
                  onClick={onRowClick ? () => onRowClick(row.original) : undefined}
                  className={cn(onRowClick && 'cursor-pointer')}
                >
                  {row.getVisibleCells().map((cell) => (
                    <TableCell key={cell.id}>
                      {flexRender(cell.column.columnDef.cell, cell.getContext())}
                    </TableCell>
                  ))}
                </TableRow>
              ))}

            {!loading && data.length === 0 && (
              <TableRow className="hover:bg-transparent">
                <TableCell colSpan={columns.length} className="h-52">
                  <div className="flex flex-col items-center justify-center gap-2 text-muted-foreground">
                    <Inbox className="size-7 opacity-50" />
                    <p className="text-sm">{emptyText || '暂无数据'}</p>
                  </div>
                </TableCell>
              </TableRow>
            )}
          </TableBody>
        </Table>
      </div>

      {/* 手机：卡片列表 */}
      <div className="md:hidden">
        {loading &&
          Array.from({ length: 4 }).map((_, index) => (
            <div
              key={`card-skeleton-${index}`}
              className="flex flex-col gap-2 border-b border-border/70 px-3 py-3.5 last:border-b-0"
            >
              <Skeleton className="h-4 w-2/3" />
              <Skeleton className="h-3 w-1/2" />
            </div>
          ))}

        {!loading &&
          table.getRowModel().rows.map((row) => (
            <div
              key={row.id}
              role={onRowClick ? 'button' : undefined}
              tabIndex={onRowClick ? 0 : undefined}
              onClick={
                onRowClick ? () => onRowClick(row.original) : undefined
              }
              onKeyDown={
                onRowClick
                  ? (event) => {
                      if (event.key === 'Enter' || event.key === ' ') {
                        event.preventDefault()
                        onRowClick(row.original)
                      }
                    }
                  : undefined
              }
              className={cn(
                'border-b border-border/70 px-3 py-3.5 last:border-b-0',
                onRowClick &&
                  'cursor-pointer transition active:bg-muted/60 focus-visible:bg-muted/60 focus-visible:outline-none',
              )}
            >
              {renderCard ? (
                renderCard(row.original)
              ) : (
                <div className="flex flex-col gap-1">
                  {row
                    .getVisibleCells()
                    .filter(
                      (cell) =>
                        cell.column.id !== 'actions' && cell.column.id !== 'open',
                    )
                    .slice(0, 3)
                    .map((cell) => (
                      <div key={cell.id} className="min-w-0 text-sm">
                        {flexRender(
                          cell.column.columnDef.cell,
                          cell.getContext(),
                        )}
                      </div>
                    ))}
                </div>
              )}
            </div>
          ))}

        {!loading && data.length === 0 && (
          <div className="flex flex-col items-center justify-center gap-2 px-3 py-14 text-muted-foreground">
            <Inbox className="size-7 opacity-50" />
            <p className="text-sm">{emptyText || '暂无数据'}</p>
          </div>
        )}
      </div>

      <div className="flex flex-col gap-3 border-t border-border/70 px-3 py-2.5 text-sm md:flex-row md:items-center md:justify-between">
        <p className="text-xs text-muted-foreground">
          共 <span className="font-medium text-foreground">{total}</span> 条
          {total > 0 && (
            <span className="ml-2">
              第 {page} / {pageCount} 页
            </span>
          )}
        </p>

        {/* 手机：只保留上一页 / 下一页 */}
        <div className="flex items-center justify-between gap-2 md:hidden">
          <Button
            variant="outline"
            size="sm"
            className="flex-1"
            disabled={page <= 1}
            onClick={() => onPageChange(page - 1)}
          >
            <ChevronLeft />
            上一页
          </Button>
          <span className="shrink-0 px-2 text-xs text-muted-foreground tabular-nums">
            {page} / {pageCount}
          </span>
          <Button
            variant="outline"
            size="sm"
            className="flex-1"
            disabled={page >= pageCount}
            onClick={() => onPageChange(page + 1)}
          >
            下一页
            <ChevronRight />
          </Button>
        </div>

        <div className="hidden items-center gap-1 md:flex">
          <Button
            variant="outline"
            size="icon-sm"
            disabled={page <= 1}
            onClick={() => onPageChange(page - 1)}
            aria-label="上一页"
          >
            <ChevronLeft />
          </Button>
          {pages.map((value) => (
            <Button
              key={value}
              variant={value === page ? 'default' : 'ghost'}
              size="icon-sm"
              onClick={() => onPageChange(value)}
            >
              {value}
            </Button>
          ))}
          <Button
            variant="outline"
            size="icon-sm"
            disabled={page >= pageCount}
            onClick={() => onPageChange(page + 1)}
            aria-label="下一页"
          >
            <ChevronRight />
          </Button>
        </div>
      </div>
    </div>
  )
}
