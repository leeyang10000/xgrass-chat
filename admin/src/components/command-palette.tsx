import { useNavigate } from '@tanstack/react-router'
import { CornerDownLeft, Search } from 'lucide-react'
import { useEffect, useMemo, useRef, useState } from 'react'

import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogTitle,
} from '@/components/ui/dialog'
import { Input } from '@/components/ui/input'
import { allNavItems } from '@/lib/nav'
import { cn } from '@/lib/utils'

type CommandPaletteProps = {
  open: boolean
  onOpenChange: (open: boolean) => void
}

export function CommandPalette({ open, onOpenChange }: CommandPaletteProps) {
  const navigate = useNavigate()
  const [query, setQuery] = useState('')
  const [active, setActive] = useState(0)
  const inputRef = useRef<HTMLInputElement>(null)

  const items = useMemo(() => {
    const keyword = query.trim().toLowerCase()
    if (!keyword) return allNavItems
    return allNavItems.filter((item) => {
      const haystack = [item.label, item.to, ...(item.keywords || [])]
        .join(' ')
        .toLowerCase()
      return haystack.includes(keyword)
    })
  }, [query])

  useEffect(() => {
    if (!open) return
    setQuery('')
    setActive(0)
    const timer = window.setTimeout(() => inputRef.current?.focus(), 50)
    return () => window.clearTimeout(timer)
  }, [open])

  useEffect(() => {
    setActive(0)
  }, [query])

  function go(index: number) {
    const item = items[index]
    if (!item) return
    onOpenChange(false)
    void navigate({ to: item.to as never })
  }

  function onKeyDown(event: React.KeyboardEvent<HTMLInputElement>) {
    if (event.key === 'ArrowDown') {
      event.preventDefault()
      setActive((value) => (items.length ? (value + 1) % items.length : 0))
    } else if (event.key === 'ArrowUp') {
      event.preventDefault()
      setActive((value) =>
        items.length ? (value - 1 + items.length) % items.length : 0,
      )
    } else if (event.key === 'Enter') {
      event.preventDefault()
      go(active)
    }
  }

  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent
        showCloseButton={false}
        className="top-[18%] max-w-xl translate-y-0 gap-0 overflow-hidden p-0 max-md:top-[calc(env(safe-area-inset-top)+3.5rem)] max-md:w-[calc(100%-1.5rem)] max-md:max-w-none sm:max-w-xl"
      >
        <DialogTitle className="sr-only">跳转模块</DialogTitle>
        <DialogDescription className="sr-only">
          输入关键词查找后台模块
        </DialogDescription>
        <div className="flex items-center gap-2 border-b border-border px-4">
          <Search className="size-4 shrink-0 text-muted-foreground" />
          <Input
            ref={inputRef}
            value={query}
            onChange={(event) => setQuery(event.target.value)}
            onKeyDown={onKeyDown}
            placeholder="搜索模块，例如：邀请码、用户"
            className="h-12 border-0 bg-transparent px-0 shadow-none focus-visible:ring-0"
          />
          <kbd className="hidden rounded border border-border bg-muted px-1.5 py-0.5 text-[10px] text-muted-foreground md:inline">
            ESC
          </kbd>
        </div>
        <div className="max-h-[min(22rem,55dvh)] overflow-y-auto p-2 scrollbar-thin">
          {items.length === 0 && (
            <p className="px-3 py-8 text-center text-sm text-muted-foreground">
              没有匹配的模块
            </p>
          )}
          {items.map((item, index) => {
            const Icon = item.icon
            return (
              <button
                key={item.to}
                type="button"
                onMouseEnter={() => setActive(index)}
                onClick={() => go(index)}
                className={cn(
                  'flex w-full items-center gap-3 rounded-lg px-3 py-2.5 text-left text-sm transition',
                  index === active
                    ? 'bg-leaf-soft text-accent-foreground'
                    : 'text-foreground hover:bg-muted',
                )}
              >
                <Icon className="size-4 text-muted-foreground" />
                <span className="flex-1">{item.label}</span>
                {index === active && (
                  <CornerDownLeft className="size-3.5 text-muted-foreground" />
                )}
              </button>
            )
          })}
        </div>
        <div className="hidden items-center gap-3 border-t border-border px-4 py-2 text-[11px] text-muted-foreground md:flex">
          <span>↑ ↓ 选择</span>
          <span>↵ 跳转</span>
          <span className="ml-auto">Ctrl / ⌘ + K</span>
        </div>
      </DialogContent>
    </Dialog>
  )
}
