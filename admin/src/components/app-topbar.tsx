import { useNavigate } from '@tanstack/react-router'
import {
  ChevronRight,
  LogOut,
  Menu,
  Moon,
  Search,
  Sun,
  UserRound,
} from 'lucide-react'
import { Fragment } from 'react'

import { Button } from '@/components/ui/button'
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuLabel,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from '@/components/ui/dropdown-menu'
import { api } from '@/lib/api'
import { breadcrumbFor } from '@/lib/nav'
import { useAuthStore } from '@/stores/auth'
import { useUiStore } from '@/stores/ui'

export function AppTopbar({
  pathname,
  onOpenCommand,
  onOpenMobile,
}: {
  pathname: string
  onOpenCommand: () => void
  onOpenMobile: () => void
}) {
  const email = useAuthStore((state) => state.user?.email ?? null)
  const logout = useAuthStore((state) => state.logout)
  const theme = useUiStore((state) => state.theme)
  const toggleTheme = useUiStore((state) => state.toggleTheme)
  const navigate = useNavigate()
  const crumbs = breadcrumbFor(pathname)

  async function onLogout() {
    try {
      await api.logout()
    } catch {
      // The local session is cleared even when the network call fails.
    }
    logout()
    void navigate({ to: '/login' })
  }

  return (
    <header className="sticky top-0 z-30 flex h-[calc(3.5rem+env(safe-area-inset-top))] items-center gap-3 border-b border-border/70 bg-background/85 px-[max(1rem,env(safe-area-inset-left))] pt-[env(safe-area-inset-top)] backdrop-blur-md md:px-6">
      <Button
        variant="ghost"
        size="icon-sm"
        className="-ml-1 md:hidden"
        onClick={onOpenMobile}
        aria-label="打开菜单"
      >
        <Menu />
      </Button>

      <div className="flex min-w-0 items-center gap-1.5 text-sm">
        {crumbs.map((crumb, index) => (
          <Fragment key={`${crumb.label}-${index}`}>
            {index > 0 && (
              <ChevronRight className="size-3.5 shrink-0 text-muted-foreground/60" />
            )}
            <span
              className={
                index === crumbs.length - 1
                  ? 'truncate font-medium text-foreground'
                  : 'truncate text-muted-foreground'
              }
            >
              {crumb.label}
            </span>
          </Fragment>
        ))}
      </div>

      <div className="ml-auto flex items-center gap-1">
        <button
          type="button"
          onClick={onOpenCommand}
          className="hidden h-8 items-center gap-2 rounded-lg border border-border bg-card px-2.5 text-xs text-muted-foreground transition hover:bg-accent sm:flex"
        >
          <Search className="size-3.5" />
          搜索模块
          <kbd className="rounded border border-border bg-muted px-1 py-0.5 text-[10px]">
            ⌘K
          </kbd>
        </button>

        <Button
          variant="ghost"
          size="icon-sm"
          className="sm:hidden"
          onClick={onOpenCommand}
          aria-label="搜索模块"
          title="搜索模块"
        >
          <Search />
        </Button>

        <Button
          variant="ghost"
          size="icon-sm"
          onClick={toggleTheme}
          aria-label={theme === 'dark' ? '切换到浅色' : '切换到深色'}
          title={theme === 'dark' ? '切换到浅色' : '切换到深色'}
        >
          {theme === 'dark' ? <Sun /> : <Moon />}
        </Button>

        <DropdownMenu>
          <DropdownMenuTrigger asChild>
            <Button variant="ghost" size="sm" className="gap-2 pl-1.5">
              <span className="flex size-6 items-center justify-center rounded-full bg-leaf-soft text-primary">
                <UserRound className="size-3.5" />
              </span>
              <span className="hidden max-w-44 truncate sm:inline">
                {email || '管理员'}
              </span>
            </Button>
          </DropdownMenuTrigger>
          <DropdownMenuContent align="end" className="w-56">
            <DropdownMenuLabel>
              <span className="block truncate text-sm font-medium text-foreground">
                {email || '管理员'}
              </span>
              <span className="text-[11px] text-muted-foreground">管理员</span>
            </DropdownMenuLabel>
            <DropdownMenuSeparator />
            <DropdownMenuItem onSelect={() => void onLogout()}>
              <LogOut />
              退出登录
            </DropdownMenuItem>
          </DropdownMenuContent>
        </DropdownMenu>
      </div>
    </header>
  )
}
