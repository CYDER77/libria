import { describe, expect, it } from 'vitest'

import { isApple, isNewConversationShortcut } from './shortcuts'

function keys(key: string, pressed: Partial<Record<'ctrl' | 'meta' | 'alt' | 'shift', boolean>>) {
  return {
    key,
    ctrlKey: pressed.ctrl ?? false,
    metaKey: pressed.meta ?? false,
    altKey: pressed.alt ?? false,
    shiftKey: pressed.shift ?? false,
  }
}

describe('the new conversation shortcut', () => {
  it('is Ctrl+N on Linux and Windows', () => {
    expect(isNewConversationShortcut(keys('n', { ctrl: true }), false)).toBe(true)
    expect(isNewConversationShortcut(keys('n', { meta: true }), false)).toBe(false)
  })

  it('is Command+N on Apple systems', () => {
    expect(isNewConversationShortcut(keys('n', { meta: true }), true)).toBe(true)
    expect(isNewConversationShortcut(keys('n', { ctrl: true }), true)).toBe(false)
  })

  it('works with Caps Lock on', () => {
    expect(isNewConversationShortcut(keys('N', { ctrl: true }), false)).toBe(true)
  })

  it('leaves the other combinations alone', () => {
    expect(isNewConversationShortcut(keys('n', {}), false)).toBe(false)
    expect(isNewConversationShortcut(keys('n', { ctrl: true, shift: true }), false)).toBe(false)
    expect(isNewConversationShortcut(keys('n', { ctrl: true, alt: true }), false)).toBe(false)
    expect(isNewConversationShortcut(keys('m', { ctrl: true }), false)).toBe(false)
  })
})

describe('telling an Apple system', () => {
  it('reads it from the user agent', () => {
    expect(
      isApple('Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML)'),
    ).toBe(true)
    expect(isApple('Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/605.1.15 (KHTML)')).toBe(false)
    expect(isApple('Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36')).toBe(false)
  })
})
