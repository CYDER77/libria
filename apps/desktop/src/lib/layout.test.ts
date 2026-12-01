import { describe, expect, it } from 'vitest'

import { SIDEBAR_COLLAPSED_KEY, SidebarLayout } from './layout.svelte'
import { setNarrowWindow } from './testing/media'

describe('the sidebar on a wide window', () => {
  it('is open at first', () => {
    const layout = new SidebarLayout()

    expect(layout.narrow).toBe(false)
    expect(layout.open).toBe(true)
  })

  it('folds away and comes back, and stays as the user left it at the next start', () => {
    const layout = new SidebarLayout()

    layout.toggle()

    expect(layout.open).toBe(false)
    expect(localStorage.getItem(SIDEBAR_COLLAPSED_KEY)).toBe('true')
    expect(new SidebarLayout().open).toBe(false)

    layout.toggle()

    expect(layout.open).toBe(true)
    expect(new SidebarLayout().open).toBe(true)
  })

  it('stays open when a conversation is chosen', () => {
    const layout = new SidebarLayout()

    layout.dismiss()

    expect(layout.open).toBe(true)
  })
})

describe('the sidebar on a narrow window', () => {
  it('is closed at first, even if the user left it open on a wide window', () => {
    setNarrowWindow(true)

    const layout = new SidebarLayout()

    expect(layout.narrow).toBe(true)
    expect(layout.open).toBe(false)
  })

  it('opens over the conversation and closes once a conversation is chosen', () => {
    setNarrowWindow(true)
    const layout = new SidebarLayout()

    layout.toggle()
    expect(layout.open).toBe(true)

    layout.dismiss()
    expect(layout.open).toBe(false)
  })

  it('does not change what the wide window remembers', () => {
    setNarrowWindow(true)
    const layout = new SidebarLayout()

    layout.toggle()

    expect(localStorage.getItem(SIDEBAR_COLLAPSED_KEY)).toBeNull()
  })

  it('follows the window as it is resized', () => {
    const layout = new SidebarLayout()

    setNarrowWindow(true)
    expect(layout.open).toBe(false)

    setNarrowWindow(false)
    expect(layout.open).toBe(true)
  })
})
