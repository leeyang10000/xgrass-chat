import { Link } from '@tanstack/react-router'
import { ChevronsLeft, ChevronsRight, Leaf } from 'lucide-react'

import { Button } from '@/components/ui/button'
import {
  Sheet,
  SheetContent,
  SheetDescription,
  SheetTitle,
} from '@/components/ui/sheet'
import { isNavActive, navGroups } from '@/lib/nav'
import { cn } from '@/lib/utils'
import { useUiStore } from '@/stores/ui'

function SidebarNav({
  collapsed,
  pathname,
  onNavigate,
}: {
  collapsed: boolean
  pathname: string
  onNavigate?: () => void
}) {
  return (
    <nav className="flex flex-1 flex-col gap-6 overflow-y-auto px-3 py-4 scrollbar-thin">
      {navGroups.map((group) => (
        <div key={group.title} className="flex flex-col gap-1">
          {!collapsed ? (
            <p className="px-3 pb-1 text-[11px] font-semibold tracking-wider text-muted-foreground/80 uppercase">
              {group.title}
            </p>
          ) : (
            <div className="mx-auto mb-1 h-px w-6 bg-sidebar-border" />
          )}
          {group.items.map((item) => {
            const Icon = item.icon
            const active = isNavActive(pathname, item.to)
            return (
              <Link
                key={item.to}
                to={item.to as never}
                onClick={onNavigate}
                title={collapsed ? item.label : undefined}
                className={cn(
                  'group flex min-h-11 items-center gap-3 rounded-lg px-3 py-2 text-sm font-medium transition-all md:min-h-0',
                  collapsed && 'justify-center px-0',
                  active
                    ? 'bg-sidebar-accent text-sidebar-accent-foreground shadow-xs'
                    : 'text-sidebar-foreground/85 hover:bg-sidebar-accent/50 hover:text-sidebar-accent-foreground',
                )}
              >
                <Icon
                  className={cn(
                    'size-[18px] shrink-0 transition-colors',
                    active
                      ? 'text-primary'
                      : 'text-muted-foreground group-hover:text-foreground',
                  )}
                />
                {!collapsed && <span className="truncate">{item.label}</span>}
              </Link>
            )
          })}
        </div>
      ))}
    </nav>
  )
}

function Brand({ collapsed }: { collapsed: boolean }) {
  return (
    <div
      className={cn(
        'flex h-14 items-center gap-2.5 border-b border-sidebar-border px-4',
        collapsed && 'justify-center px-0',
      )}
    >
      <div className="flex size-8 shrink-0 items-center justify-center rounded-lg bg-primary text-primary-foreground shadow-sm">
        <Leaf className="size-4" />
      </div>
      {!collapsed && (
        <div className="min-w-0">
          <p className="truncate text-sm font-semibold">Xgrass Chat</p>
          <p className="truncate text-[10px] text-muted-foreground">管理后台</p>
        </div>
      )}
    </div>
  )
}

export function AppSidebar({ pathname }: { pathname: string }) {
  const collapsed = useUiStore((state) => state.collapsed)
  const toggleCollapsed = useUiStore((state) => state.toggleCollapsed)

  return (
    <aside
      className={cn(
        'sticky top-0 hidden h-svh shrink-0 flex-col border-r border-sidebar-border bg-sidebar transition-[width] duration-200 md:flex',
        collapsed ? 'w-[72px]' : 'w-60',
      )}
    >
      <Brand collapsed={collapsed} />
      <SidebarNav collapsed={collapsed} pathname={pathname} />
      <div className="border-t border-sidebar-border p-2">
        <Button
          variant="ghost"
          size={collapsed ? 'icon' : 'sm'}
          onClick={toggleCollapsed}
          className={cn(
            'w-full text-muted-foreground',
            collapsed && 'mx-auto w-9',
          )}
        >
          {collapsed ? (
            <ChevronsRight className="size-4" />
          ) : (
            <>
              <ChevronsLeft className="size-4" />
              收起侧栏
            </>
          )}
        </Button>
      </div>
    </aside>
  )
}

export function MobileSidebar({
  open,
  onOpenChange,
  pathname,
}: {
  open: boolean
  onOpenChange: (open: boolean) => void
  pathname: string
}) {
  return (
    <Sheet open={open} onOpenChange={onOpenChange}>
      <SheetContent
        side="left"
        className="w-[min(18rem,85vw)] gap-0 bg-sidebar p-0 pt-[env(safe-area-inset-top)]"
      >
        <SheetTitle className="sr-only">导航菜单</SheetTitle>
        <SheetDescription className="sr-only">选择后台模块</SheetDescription>
        <Brand collapsed={false} />
        <SidebarNav
          collapsed={false}
          pathname={pathname}
          onNavigate={() => onOpenChange(false)}
        />
      </SheetContent>
    </Sheet>
  )
}
