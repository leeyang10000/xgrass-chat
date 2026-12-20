import * as DialogPrimitive from '@radix-ui/react-dialog'
import { X } from 'lucide-react'
import type { ComponentProps } from 'react'

import { cn } from '@/lib/utils'

/**
 * 手机上是底部抽屉（可滚动，底栏按钮贴底），md 以上仍是居中 Dialog。
 * 基于现有的 Radix Dialog，不额外引入依赖。
 */
const ResponsiveDialog = DialogPrimitive.Root
const ResponsiveDialogTrigger = DialogPrimitive.Trigger
const ResponsiveDialogClose = DialogPrimitive.Close

function ResponsiveDialogContent({
  className,
  children,
  showCloseButton = true,
  ...props
}: ComponentProps<typeof DialogPrimitive.Content> & { showCloseButton?: boolean }) {
  return (
    <DialogPrimitive.Portal>
      <DialogPrimitive.Overlay
        data-slot="responsive-dialog-overlay"
        className="fixed inset-0 z-50 bg-black/45 backdrop-blur-[2px] data-[state=open]:animate-in data-[state=closed]:animate-out data-[state=closed]:fade-out-0 data-[state=open]:fade-in-0"
      />
      <DialogPrimitive.Content
        data-slot="responsive-dialog-content"
        className={cn(
          'fixed z-50 flex flex-col overflow-y-auto overscroll-contain border-border bg-popover shadow-xl outline-none',
          'max-md:inset-x-0 max-md:bottom-0 max-md:max-h-[90dvh] max-md:rounded-t-2xl max-md:border-t max-md:pb-[env(safe-area-inset-bottom)]',
          'data-[state=open]:animate-in data-[state=closed]:animate-out data-[state=closed]:fade-out-0 data-[state=open]:fade-in-0',
          'max-md:data-[state=closed]:slide-out-to-bottom max-md:data-[state=open]:slide-in-from-bottom',
          'md:top-1/2 md:left-1/2 md:max-h-[85svh] md:w-[calc(100%-2rem)] md:max-w-lg md:-translate-x-1/2 md:-translate-y-1/2 md:gap-4 md:rounded-xl md:border md:p-6',
          'md:data-[state=closed]:zoom-out-95 md:data-[state=open]:zoom-in-95',
          className,
        )}
        {...props}
      >
        {children}
        {showCloseButton && (
          <DialogPrimitive.Close className="absolute top-2.5 right-2.5 z-20 rounded-md p-2 text-muted-foreground opacity-70 transition hover:bg-accent hover:opacity-100 md:top-4 md:right-4 md:p-1">
            <X className="size-4" />
            <span className="sr-only">关闭</span>
          </DialogPrimitive.Close>
        )}
      </DialogPrimitive.Content>
    </DialogPrimitive.Portal>
  )
}

function ResponsiveDialogHeader({
  className,
  children,
  ...props
}: ComponentProps<'div'>) {
  return (
    <div
      data-slot="responsive-dialog-header"
      className={cn(
        'sticky top-0 z-10 flex flex-col gap-1.5 border-b border-border/70 bg-popover px-5 pt-3 pb-3 text-left md:static md:border-0 md:bg-transparent md:p-0',
        className,
      )}
      {...props}
    >
      <span className="mx-auto mb-1 h-1 w-10 rounded-full bg-border md:hidden" />
      {children}
    </div>
  )
}

function ResponsiveDialogFooter({ className, ...props }: ComponentProps<'div'>) {
  return (
    <div
      data-slot="responsive-dialog-footer"
      className={cn(
        'sticky bottom-0 z-10 mt-auto flex flex-col-reverse gap-2 border-t border-border/70 bg-popover px-5 py-3 pb-[max(0.75rem,env(safe-area-inset-bottom))] sm:flex-row sm:justify-end md:static md:border-0 md:bg-transparent md:p-0',
        className,
      )}
      {...props}
    />
  )
}

function ResponsiveDialogBody({ className, ...props }: ComponentProps<'div'>) {
  return (
    <div
      data-slot="responsive-dialog-body"
      className={cn('flex flex-col gap-4 px-5 py-4 md:p-0', className)}
      {...props}
    />
  )
}

function ResponsiveDialogTitle({
  className,
  ...props
}: ComponentProps<typeof DialogPrimitive.Title>) {
  return (
    <DialogPrimitive.Title
      data-slot="responsive-dialog-title"
      className={cn('pr-8 text-lg leading-none font-semibold', className)}
      {...props}
    />
  )
}

function ResponsiveDialogDescription({
  className,
  ...props
}: ComponentProps<typeof DialogPrimitive.Description>) {
  return (
    <DialogPrimitive.Description
      data-slot="responsive-dialog-description"
      className={cn('text-sm text-muted-foreground', className)}
      {...props}
    />
  )
}

export {
  ResponsiveDialog,
  ResponsiveDialogBody,
  ResponsiveDialogClose,
  ResponsiveDialogContent,
  ResponsiveDialogDescription,
  ResponsiveDialogFooter,
  ResponsiveDialogHeader,
  ResponsiveDialogTitle,
  ResponsiveDialogTrigger,
}
