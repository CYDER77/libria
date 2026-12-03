import { render, screen } from '@testing-library/svelte'
import { beforeEach, describe, expect, it, vi } from 'vitest'

import type { ChatMessage } from '../chat/session.svelte'
import { i18n } from '../i18n'
import MessageList from './MessageList.svelte'

beforeEach(() => {
  i18n.locale = 'en'
})

const flush = () => new Promise((resolve) => setTimeout(resolve, 0))

function message(role: 'user' | 'assistant', text: string, streaming = false): ChatMessage {
  return { role, text, interrupted: false, streaming }
}

const callbacks = { onOpenLink: vi.fn(), onCopy: vi.fn() }

// jsdom computes no layout: the list's sizes are played by hand, and each
// rendered message makes it 100 pixels taller.
function playLayout(list: HTMLElement) {
  let scrollTop = 0
  const height = () => 400 + list.querySelectorAll('li').length * 100
  Object.defineProperties(list, {
    clientHeight: { get: () => 400 },
    scrollHeight: { get: height },
    scrollTop: {
      get: () => scrollTop,
      set: (value: number) => {
        scrollTop = Math.max(0, Math.min(value, height() - 400))
      },
    },
  })
}

/** The list at its bottom, as it is kept while it follows, then scrolled to the top by the user. */
function userScrollsToTheTop(list: HTMLElement) {
  list.scrollTop = list.scrollHeight - list.clientHeight
  list.dispatchEvent(new Event('scroll'))
  list.scrollTop = 0
  list.dispatchEvent(new Event('scroll'))
}

describe('the message list', () => {
  it('scrolls back to the newest message when the user sends one, even after scrolling up', async () => {
    const first = [message('user', 'one'), message('assistant', 'two')]
    const { rerender } = render(MessageList, { props: { messages: first, ...callbacks } })
    const list = screen.getByRole('log')
    playLayout(list)

    userScrollsToTheTop(list)
    await rerender({ messages: [...first, message('assistant', 'three')] })
    await flush()
    expect(list.scrollTop).toBe(0)

    await rerender({
      messages: [...first, message('user', 'four'), message('assistant', '', true)],
    })
    await flush()
    expect(list.scrollTop).toBe(list.scrollHeight - list.clientHeight)
  })

  it('shows the bottom of the conversation the user switches to, even after scrolling up', async () => {
    const first = [message('user', 'one'), message('assistant', 'two')]
    const { rerender } = render(MessageList, {
      props: { conversation: 'a', messages: first, ...callbacks },
    })
    const list = screen.getByRole('log')
    playLayout(list)
    userScrollsToTheTop(list)

    await rerender({
      conversation: 'b',
      messages: [message('user', 'three'), message('assistant', 'four'), message('assistant', 'five')],
    })
    await flush()

    expect(list.scrollTop).toBe(list.scrollHeight - list.clientHeight)
  })

  it('says when the reply waits for the model to be free', () => {
    render(MessageList, {
      props: {
        messages: [message('user', 'one'), message('assistant', '', true)],
        waiting: true,
        ...callbacks,
      },
    })

    expect(screen.getByRole('status').textContent).toContain(i18n.m.chat.waiting)
    expect(screen.getByRole('status').textContent).not.toContain(i18n.m.chat.writing)
  })

  it('tells assistive technologies to wait while a reply is being written', () => {
    render(MessageList, {
      props: { messages: [message('user', 'one'), message('assistant', '', true)], ...callbacks },
    })

    expect(screen.getByRole('log').getAttribute('aria-busy')).toBe('true')
    expect(screen.getByRole('status').textContent).toContain(i18n.m.chat.writing)
  })
})
