import { CalendarDays, X } from 'lucide-react'
import { useRef } from 'react'

import { cn } from '@/lib/utils'

export function DatePicker({
  value,
  onChange,
  placeholder = '选择日期',
  className,
}: {
  value: string
  onChange: (value: string) => void
  placeholder?: string
  className?: string
}) {
  const inputRef = useRef<HTMLInputElement>(null)

  function openPicker() {
    const input = inputRef.current
    if (!input) return
    // 原生日期输入在中文/英式系统里会显示成 18/11/2026，
    // 这里用按钮展示统一的 yyyy-MM-dd，再唤起系统日期面板。
    if (typeof input.showPicker === 'function') {
      input.showPicker()
      return
    }
    input.focus()
    input.click()
  }

  return (
    <div
      className={cn(
        'relative flex h-11 w-full items-center rounded-lg border border-input bg-card text-base shadow-xs transition-[color,box-shadow] md:h-9 md:text-sm',
        'focus-within:border-ring focus-within:ring-[3px] focus-within:ring-ring/30',
        className,
      )}
    >
      <CalendarDays className="pointer-events-none absolute left-3 size-4 text-muted-foreground" />
      <button
        type="button"
        onClick={openPicker}
        className="flex h-full w-full items-center rounded-lg pr-8 pl-9 text-left outline-none"
      >
        <span
          className={cn(
            'truncate font-mono tabular-nums',
            !value && 'font-sans text-muted-foreground/70',
          )}
        >
          {value || placeholder}
        </span>
      </button>
      <input
        ref={inputRef}
        type="date"
        value={value}
        onChange={(event) => onChange(event.target.value)}
        className="pointer-events-none absolute inset-0 h-full w-full opacity-0"
        tabIndex={-1}
        aria-hidden="true"
      />
      {value ? (
        <button
          type="button"
          onClick={() => onChange('')}
          className="absolute top-1/2 right-2 z-10 -translate-y-1/2 rounded p-0.5 text-muted-foreground transition hover:bg-accent"
          aria-label="清除日期"
        >
          <X className="size-3.5" />
        </button>
      ) : null}
    </div>
  )
}
