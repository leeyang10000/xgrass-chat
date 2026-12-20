import { create } from 'zustand'
import { persist } from 'zustand/middleware'

import type { ServerUser } from '@/lib/types'

type AuthState = {
  user: ServerUser | null
  setUser: (user: ServerUser) => void
  logout: () => void
}

export const useAuthStore = create<AuthState>()(
  persist(
    (set) => ({
      user: null,
      setUser: (user) => set({ user }),
      logout: () => set({ user: null }),
    }),
    { name: 'xgrass-chat-admin-auth' },
  ),
)
