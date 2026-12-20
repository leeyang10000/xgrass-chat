import {
  Link,
  createRootRoute,
  Outlet,
  type ErrorComponentProps,
} from '@tanstack/react-router'
import { useEffect } from 'react'

import { useUiStore } from '@/stores/ui'

export const Route = createRootRoute({
  component: RootComponent,
  notFoundComponent: NotFound,
  errorComponent: ErrorPage,
})

function RootComponent() {
  const theme = useUiStore((state) => state.theme)

  useEffect(() => {
    document.documentElement.classList.toggle('dark', theme === 'dark')
  }, [theme])

  return <Outlet />
}

function NotFound() {
  return (
    <div className="flex min-h-svh flex-col items-center justify-center gap-4 p-6 text-center">
      <p className="text-6xl font-semibold text-leaf">404</p>
      <p className="text-muted-foreground">这个页面不存在，或者已被移动。</p>
      <Link
        to="/"
        className="rounded-lg bg-primary px-4 py-2 text-sm font-medium text-primary-foreground"
      >
        回到总览
      </Link>
    </div>
  )
}

function ErrorPage({ error }: ErrorComponentProps) {
  return (
    <div className="flex min-h-svh flex-col items-center justify-center gap-4 p-6 text-center">
      <p className="text-lg font-semibold">页面出错了</p>
      <p className="max-w-md text-sm text-muted-foreground">
        {error instanceof Error ? error.message : String(error)}
      </p>
      <button
        type="button"
        onClick={() => window.location.reload()}
        className="rounded-lg bg-primary px-4 py-2 text-sm font-medium text-primary-foreground"
      >
        刷新重试
      </button>
    </div>
  )
}
