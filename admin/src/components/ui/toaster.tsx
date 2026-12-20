import { Toaster as SonnerToaster } from 'sonner'

import { useUiStore } from '@/stores/ui'

export function Toaster() {
  const theme = useUiStore((state) => state.theme)
  return (
    <SonnerToaster
      theme={theme}
      position="bottom-right"
      offset={{ bottom: '1.25rem' }}
      mobileOffset={{ bottom: 'calc(env(safe-area-inset-bottom) + 5.5rem)' }}
      richColors
      closeButton
      toastOptions={{
        classNames: {
          toast: 'rounded-xl border-border shadow-lg',
        },
      }}
    />
  )
}
