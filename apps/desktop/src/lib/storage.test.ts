import { afterEach, describe, expect, it, vi } from 'vitest'

import { readStored, store } from './storage'

afterEach(() => {
  vi.restoreAllMocks()
})

describe('the webview’s local storage', () => {
  it('gives back what was stored', () => {
    store('libria.test', 'kept')

    expect(readStored('libria.test')).toBe('kept')
  })

  it('forgets a key stored as null', () => {
    store('libria.test', 'kept')

    store('libria.test', null)

    expect(readStored('libria.test')).toBeNull()
    expect(localStorage.getItem('libria.test')).toBeNull()
  })

  it('reads nothing, and fails nothing, when storage is refused', () => {
    vi.spyOn(Storage.prototype, 'getItem').mockImplementation(() => {
      throw new DOMException('refused', 'SecurityError')
    })
    vi.spyOn(Storage.prototype, 'setItem').mockImplementation(() => {
      throw new DOMException('refused', 'SecurityError')
    })

    expect(() => store('libria.test', 'lost')).not.toThrow()
    expect(readStored('libria.test')).toBeNull()
  })
})
