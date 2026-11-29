import { render, screen } from '@testing-library/svelte'
import userEvent from '@testing-library/user-event'
import { beforeEach, describe, expect, it, vi } from 'vitest'

import { i18n } from '../i18n'
import Markdown from './Markdown.svelte'

beforeEach(() => {
  i18n.locale = 'en'
})

function renderMarkdown(source: string) {
  const onOpenLink = vi.fn<(url: string) => Promise<void>>(() => Promise.resolve())
  const onCopy = vi.fn<(text: string) => Promise<void>>(() => Promise.resolve())
  const result = render(Markdown, { props: { source, onOpenLink, onCopy } })
  return { ...result, onOpenLink, onCopy }
}

/** Clicks `element` and tells whether the default action was cancelled. */
function clickPreventsDefault(element: Element): boolean {
  const click = new MouseEvent('click', { bubbles: true, cancelable: true })
  element.dispatchEvent(click)
  return click.defaultPrevented
}

describe('a reply with links', () => {
  it('opens a web link in the browser instead of leaving the app', () => {
    const { onOpenLink } = renderMarkdown('See [the docs](https://example.com/docs).')

    const prevented = clickPreventsDefault(screen.getByRole('link', { name: 'the docs' }))

    expect(prevented).toBe(true)
    expect(onOpenLink).toHaveBeenCalledWith('https://example.com/docs')
  })

  it('neither follows nor opens a link that is not a web address', () => {
    const { onOpenLink } = renderMarkdown('Open [my notes](notes/today.txt).')

    const prevented = clickPreventsDefault(screen.getByRole('link', { name: 'my notes' }))

    expect(prevented).toBe(true)
    expect(onOpenLink).not.toHaveBeenCalled()
  })
})

describe('a reply with code', () => {
  const source = 'Try:\n\n```rust\nlet x = 1;\n```'

  it('copies the code, without the final line break, and says so', async () => {
    const { onCopy } = renderMarkdown(source)

    await userEvent.click(screen.getByRole('button', { name: 'Copy' }))

    expect(onCopy).toHaveBeenCalledWith('let x = 1;')
    expect(screen.getByRole('button', { name: 'Copied' })).toBeDefined()
  })

  it('says so when the copy failed', async () => {
    const { onCopy } = renderMarkdown(source)
    onCopy.mockRejectedValueOnce(new Error('denied'))

    await userEvent.click(screen.getByRole('button', { name: 'Copy' }))

    expect(screen.getByRole('button', { name: 'Could not copy' })).toBeDefined()
  })

  it('labels the copy button in the current language', () => {
    i18n.locale = 'fr'

    renderMarkdown(source)

    expect(screen.getByRole('button', { name: 'Copier' })).toBeDefined()
  })
})

describe('a hostile reply', () => {
  it('neutralises a script tag and an event handler', () => {
    const { container } = renderMarkdown(
      'Hello <script>window.pwned = true</script> <img src="x" onerror="window.pwned = true">',
    )

    expect(container.querySelector('script')).toBeNull()
    expect(container.querySelector('[onerror]')).toBeNull()
    // Asserting that nothing ran would prove nothing here: jsdom never runs
    // a script added through innerHTML, nor loads an image to fail it.
    expect(container.textContent).toContain('<script>window.pwned = true</script>')
  })
})
