import { Gift, LayoutDashboard, UsersRound } from 'lucide-react'
import type { LucideIcon } from 'lucide-react'

export type NavItem = {
  to: string
  label: string
  icon: LucideIcon
  keywords?: string[]
}

export type NavGroup = {
  title: string
  items: NavItem[]
}

export const navGroups: NavGroup[] = [
  {
    title: '工作台',
    items: [
      {
        to: '/',
        label: '总览',
        icon: LayoutDashboard,
        keywords: ['dashboard', 'home', 'overview'],
      },
    ],
  },
  {
    title: '用户与运营',
    items: [
      {
        to: '/invites',
        label: '邀请码',
        icon: Gift,
        keywords: ['invite', '邀请码', 'register'],
      },
      {
        to: '/users',
        label: '用户',
        icon: UsersRound,
        keywords: ['user', 'account', '用户', '账号'],
      },
    ],
  },
]

export const allNavItems = navGroups.flatMap((group) => group.items)

export type Crumb = { label: string; to?: string }

export function breadcrumbFor(pathname: string): Crumb[] {
  if (pathname === '/') return [{ label: '总览' }]
  const match = allNavItems
    .filter((item) => item.to !== '/')
    .find((item) => pathname === item.to || pathname.startsWith(`${item.to}/`))
  if (match) return [{ label: match.label }]
  return [{ label: '管理后台' }]
}

export function isNavActive(pathname: string, to: string): boolean {
  if (to === '/') return pathname === '/'
  return pathname === to || pathname.startsWith(`${to}/`)
}
