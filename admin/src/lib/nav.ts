import { Ban, Gift, LayoutDashboard, ListChecks, ScrollText, Server, ShieldCheck, UsersRound, Waypoints } from 'lucide-react'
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
  {
    title: '远程访问',
    items: [
      { to: '/relay-devices', label: '设备管理', icon: Server, keywords: ['device', 'harness', 'client', '设备'] },
      { to: '/relay-sessions', label: '远程会话', icon: Waypoints, keywords: ['session', 'relay', '会话'] },
      { to: '/bans', label: '黑名单', icon: Ban, keywords: ['ban', 'blacklist', '黑名单', '封禁'] },
      { to: '/policies', label: '权限模板', icon: ShieldCheck, keywords: ['policy', 'quota', '权限', '配额'] },
      { to: '/usage', label: '流量统计', icon: ListChecks, keywords: ['usage', 'traffic', '流量'] },
      { to: '/audit', label: '审计日志', icon: ScrollText, keywords: ['audit', 'log', '审计'] },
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
