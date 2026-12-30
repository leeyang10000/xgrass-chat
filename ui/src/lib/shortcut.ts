/**
 * Global-shortcut accelerators for the desktop screenshot hotkey.
 *
 * The Rust side accepts `Control+Alt+A`-style strings (the global-hotkey
 * parser), so recording a combination is just code → accelator mapping. A
 * modifier is mandatory: a bare `A` would swallow normal typing system wide.
 */

/** Mirrors `xgrass_core::DEFAULT_SCREENSHOT_SHORTCUT`. */
export const DEFAULT_SCREENSHOT_SHORTCUT = "Control+Alt+Shift+A";

export interface ShortcutKeyEvent {
  code: string
  key: string
  ctrlKey: boolean
  altKey: boolean
  shiftKey: boolean
  metaKey: boolean
}

const MODIFIER_CODES = new Set([
  'ControlLeft',
  'ControlRight',
  'ShiftLeft',
  'ShiftRight',
  'AltLeft',
  'AltRight',
  'MetaLeft',
  'MetaRight',
  'OSLeft',
  'OSRight',
])

const MODIFIER_TOKEN_CODES = new Set(['Control', 'Shift', 'Alt', 'Meta', 'OS'])

const NAMED_CODES: Record<string, string> = {
  Space: 'Space',
  Enter: 'Enter',
  NumpadEnter: 'Enter',
  Tab: 'Tab',
  Backspace: 'Backspace',
  Delete: 'Delete',
  Insert: 'Insert',
  Home: 'Home',
  End: 'End',
  PageUp: 'PageUp',
  PageDown: 'PageDown',
  PrintScreen: 'PrintScreen',
  ArrowUp: 'Up',
  ArrowDown: 'Down',
  ArrowLeft: 'Left',
  ArrowRight: 'Right',
  Minus: '-',
  Equal: '=',
  BracketLeft: '[',
  BracketRight: ']',
  Backslash: '\\',
  Semicolon: ';',
  Quote: "'",
  Comma: ',',
  Period: '.',
  Slash: '/',
  Backquote: '`',
}

/** True while only modifiers are held; the caller should keep recording. */
export function isModifierOnly(event: ShortcutKeyEvent): boolean {
  return (
    MODIFIER_CODES.has(event.code) ||
    MODIFIER_TOKEN_CODES.has(event.key) ||
    event.key === 'Unidentified'
  )
}

function keyToken(event: ShortcutKeyEvent): string | null {
  if (isModifierOnly(event)) return null

  const letter = /^Key([A-Z])$/.exec(event.code)
  if (letter) return letter[1]

  const digit = /^(?:Digit|Numpad)([0-9])$/.exec(event.code)
  if (digit) return digit[1]

  const fn = /^F([0-9]{1,2})$/.exec(event.code)
  if (fn) {
    const number = Number(fn[1])
    return number >= 1 && number <= 24 ? `F${number}` : null
  }

  return NAMED_CODES[event.code] ?? null
}

/**
 * Canonical accelerator for a keydown, or `null` when the combination is not
 * usable yet (modifier-only) or not supported (media keys, IME keys, …).
 */
export function acceleratorFromEvent(event: ShortcutKeyEvent): string | null {
  const key = keyToken(event)
  if (!key) return null

  const modifiers: string[] = []
  if (event.ctrlKey) modifiers.push('Control')
  if (event.altKey) modifiers.push('Alt')
  if (event.shiftKey) modifiers.push('Shift')
  if (event.metaKey) modifiers.push('Super')
  if (modifiers.length === 0) return null

  return [...modifiers, key].join('+')
}

/** Human readable form for the settings row: `Ctrl + Shift + S`. */
export function acceleratorLabel(accelerator: string): string {
  const names: Record<string, string> = {
    Control: 'Ctrl',
    Alt: 'Alt',
    Shift: 'Shift',
    Super: 'Win',
    CommandOrControl: 'Ctrl',
  }
  return accelerator
    .split('+')
    .map((token) => names[token] ?? token)
    .join(' + ')
}
