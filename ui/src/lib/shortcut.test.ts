import assert from 'node:assert/strict'
import test from 'node:test'
import {
  acceleratorFromEvent,
  acceleratorLabel,
  isModifierOnly,
  type ShortcutKeyEvent,
} from './shortcut.ts'

function press(partial: Partial<ShortcutKeyEvent>): ShortcutKeyEvent {
  return {
    code: '',
    key: '',
    ctrlKey: false,
    altKey: false,
    shiftKey: false,
    metaKey: false,
    ...partial,
  }
}

test('maps key codes and modifiers to accelerators', () => {
  assert.equal(acceleratorFromEvent(press({ code: 'KeyA', key: 'a', altKey: true })), 'Alt+A')
  assert.equal(
    acceleratorFromEvent(press({ code: 'KeyA', key: 'a', altKey: true, shiftKey: true })),
    'Alt+Shift+A',
  )
  assert.equal(
    acceleratorFromEvent(
      press({ code: 'KeyS', key: 's', ctrlKey: true, shiftKey: true }),
    ),
    'Control+Shift+S',
  )
  assert.equal(
    acceleratorFromEvent(
      press({ code: 'F5', key: 'F5', ctrlKey: true, altKey: true, shiftKey: true }),
    ),
    'Control+Alt+Shift+F5',
  )
  assert.equal(
    acceleratorFromEvent(press({ code: 'Digit1', key: '!', ctrlKey: true })),
    'Control+1',
  )
  assert.equal(
    acceleratorFromEvent(press({ code: 'ArrowUp', key: 'ArrowUp', altKey: true })),
    'Alt+Up',
  )
  assert.equal(
    acceleratorFromEvent(press({ code: 'Space', key: ' ', ctrlKey: true })),
    'Control+Space',
  )
  assert.equal(
    acceleratorFromEvent(press({ code: 'KeyK', key: 'k', metaKey: true })),
    'Super+K',
  )
})

test('rejects combinations without a modifier', () => {
  assert.equal(acceleratorFromEvent(press({ code: 'KeyA', key: 'a' })), null)
  assert.equal(acceleratorFromEvent(press({ code: 'F5', key: 'F5' })), null)
})

test('recognises modifier-only and unsupported keys', () => {
  assert.equal(isModifierOnly(press({ code: 'AltLeft', key: 'Alt' })), true)
  assert.equal(isModifierOnly(press({ code: 'ControlRight', key: 'Control' })), true)
  assert.equal(isModifierOnly(press({ code: 'KeyA', key: 'a' })), false)
  assert.equal(
    acceleratorFromEvent(press({ code: 'AltLeft', key: 'Alt', altKey: true })),
    null,
  )
  assert.equal(
    acceleratorFromEvent(press({ code: 'AudioVolumeUp', key: 'AudioVolumeUp', altKey: true })),
    null,
  )
})

test('labels accelerators for the settings row', () => {
  assert.equal(acceleratorLabel('Alt+A'), 'Alt + A')
  assert.equal(acceleratorLabel('Alt+Shift+A'), 'Alt + Shift + A')
  assert.equal(
    acceleratorLabel('Control+Shift+S'),
    'Ctrl + Shift + S',
  )
  assert.equal(acceleratorLabel('Super+F5'), 'Win + F5')
})
