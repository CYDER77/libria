import { render, screen } from '@testing-library/svelte'
import userEvent from '@testing-library/user-event'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

import type { ChatMessage } from '../chat/session.svelte'
import { i18n } from '../i18n'
import { en } from '../i18n/en'
import { fr } from '../i18n/fr'
import { storedMessage } from '../testing/fake-backend'
import MessageList from './MessageList.svelte'

beforeEach(() => {
  i18n.locale = 'en'
})

const flush = () => new Promise((resolve) => setTimeout(resolve, 0))

function message(role: 'user' | 'assistant', text: string, streaming = false): ChatMessage {
  return { ...storedMessage(role, text), streaming, thinkingSince: null, answerAsked: false }
}

const callbacks = {
  onOpenLink: vi.fn(),
  onCopy: vi.fn(),
  onEndReasoning: vi.fn(),
  onContinue: vi.fn(),
  onNewConversation: vi.fn(),
  onRetry: vi.fn(),
}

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

describe('the reasoning of a reply', () => {
  const question = message('user', '17 × 23 ?')

  afterEach(() => {
    vi.useRealTimers()
  })

  /** The reply while the model thinks, for `seconds` already. */
  function thinking(seconds: number): ChatMessage {
    return {
      ...message('assistant', '', true),
      reasoning: 'Let me **compute**.',
      thinkingSince: Date.now() - seconds * 1_000,
    }
  }

  it('is folded above the answer, and opens with a click', async () => {
    const reply = { ...message('assistant', '391'), reasoning: 'Let me **compute**.' }
    render(MessageList, { props: { messages: [question, reply], ...callbacks } })

    expect(screen.queryByText('compute')).toBeNull()
    await userEvent.click(screen.getByText(en.chat.reasoning))

    const shown = await screen.findByText('compute')
    // Rendered from Markdown, as the answer is.
    expect(shown.tagName).toBe('STRONG')
    const following = shown.compareDocumentPosition(screen.getByText('391'))
    expect(following & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy()
  })

  it('is not mentioned when the model did not think', () => {
    render(MessageList, {
      props: { messages: [question, message('assistant', '391')], ...callbacks },
    })

    expect(screen.queryByText(en.chat.reasoning)).toBeNull()
  })

  it('says for how long the model has been thinking, second after second', async () => {
    vi.useFakeTimers()
    render(MessageList, { props: { messages: [question, thinking(12)], ...callbacks } })

    expect(screen.getByText(en.chat.thinkingFor(12))).toBeDefined()
    expect(screen.getByRole('status').textContent).toContain(en.chat.thinking)

    await vi.advanceTimersByTimeAsync(2_000)
    expect(screen.getByText(en.chat.thinkingFor(14))).toBeDefined()
  })

  it('stays open, once opened, when the answer comes', async () => {
    const { rerender } = render(MessageList, {
      props: { messages: [question, thinking(1)], ...callbacks },
    })
    await userEvent.click(screen.getByText(en.chat.thinkingFor(1)))
    await screen.findByText('compute')

    await rerender({
      messages: [question, { ...message('assistant', '391'), reasoning: 'Let me **compute**.' }],
    })

    expect(screen.getByText('compute')).toBeDefined()
  })

  it('is folded again in the conversation the user switches to', async () => {
    const reply = { ...message('assistant', '391'), reasoning: 'Let me **compute**.' }
    const { rerender } = render(MessageList, {
      props: { conversation: 'a', messages: [question, reply], ...callbacks },
    })
    await userEvent.click(screen.getByText(en.chat.reasoning))
    await screen.findByText('compute')

    await rerender({ conversation: 'b', messages: [question, { ...reply }] })

    expect(screen.queryByText('compute')).toBeNull()
  })

  it('can be cut short while it lasts, when the model obeys', async () => {
    const { rerender } = render(MessageList, {
      props: { messages: [question, thinking(1)], canEndReasoning: false, ...callbacks },
    })
    expect(screen.queryByRole('button', { name: en.chat.skipToAnswer })).toBeNull()

    await rerender({ canEndReasoning: true })
    await userEvent.click(screen.getByRole('button', { name: en.chat.skipToAnswer }))

    expect(callbacks.onEndReasoning).toHaveBeenCalledOnce()
  })

  it('says that the answer is coming once it was asked for', () => {
    const asked = { ...thinking(3), answerAsked: true }
    render(MessageList, {
      props: { messages: [question, asked], canEndReasoning: true, ...callbacks },
    })

    expect(screen.queryByRole('button', { name: en.chat.skipToAnswer })).toBeNull()
    const coming = screen.getByRole('button', { name: en.chat.answerComing })
    expect(coming).toHaveProperty('disabled', true)
    expect(screen.getByRole('status').textContent).toContain(en.chat.answerComing)
  })
})

describe('a reply cut before its end', () => {
  const cut = (interruption: ChatMessage['interruption']): ChatMessage => ({
    ...message('assistant', 'Once upon'),
    interruption,
  })
  const TOO_LONG = { kind: 'max_tokens' as const, tokens: 2_048 }
  const FULL = { kind: 'full_context' as const, tokens: 4_096 }

  it('names its length as the limit, and can go on', async () => {
    render(MessageList, {
      props: { messages: [message('user', 'A story'), cut(TOO_LONG)], canContinue: true, ...callbacks },
    })

    expect(screen.getByText(en.chat.cutByLength('2,048'))).toBeDefined()
    await userEvent.click(screen.getByRole('button', { name: en.chat.continue }))

    expect(callbacks.onContinue).toHaveBeenCalledOnce()
  })

  it('writes the limit as the language does', () => {
    i18n.locale = 'fr'
    render(MessageList, {
      props: { messages: [message('user', 'Une histoire'), cut(TOO_LONG)], ...callbacks },
    })

    const tokens = new Intl.NumberFormat('fr').format(2_048)
    expect(document.body.textContent).toContain(fr.chat.cutByLength(tokens))
  })

  it('cannot go on while nothing can write it', () => {
    render(MessageList, {
      props: { messages: [message('user', 'A story'), cut(TOO_LONG)], canContinue: false, ...callbacks },
    })

    expect(screen.getByRole('button', { name: en.chat.continue })).toHaveProperty('disabled', true)
  })

  it('names the context window as the limit, and offers a new conversation', async () => {
    render(MessageList, {
      props: { messages: [message('user', 'A story'), cut(FULL)], ...callbacks },
    })

    expect(screen.getByText(en.chat.cutByContext('4,096'))).toBeDefined()
    expect(screen.queryByRole('button', { name: en.chat.continue })).toBeNull()
    await userEvent.click(screen.getByRole('button', { name: en.conversations.new }))

    expect(callbacks.onNewConversation).toHaveBeenCalledOnce()
  })

  it('offers nothing when the user stopped it, nor once the conversation went on', () => {
    render(MessageList, {
      props: {
        messages: [
          message('user', 'A story'),
          cut(TOO_LONG),
          message('user', 'Another'),
          cut({ kind: 'stopped' }),
        ],
        canContinue: true,
        ...callbacks,
      },
    })

    expect(screen.getByText(en.chat.cutByLength('2,048'))).toBeDefined()
    expect(screen.getByText(en.chat.interrupted)).toBeDefined()
    expect(screen.queryByRole('button')).toBeNull()
  })
})

describe('a message without an answer', () => {
  const question = message('user', 'Hello')
  const onlyThought: ChatMessage = {
    ...message('assistant', ''),
    reasoning: 'Hmm',
    interruption: { kind: 'stopped' },
  }

  it('says so, and can be tried again', async () => {
    callbacks.onRetry.mockClear()
    render(MessageList, {
      props: { messages: [question], unanswered: true, canRetry: true, ...callbacks },
    })

    expect(screen.getByText(en.chat.noReply)).toBeDefined()
    await userEvent.click(screen.getByRole('button', { name: en.chat.retry }))

    expect(callbacks.onRetry).toHaveBeenCalledOnce()
  })

  it('can be tried again under what the model only thought', async () => {
    callbacks.onRetry.mockClear()
    render(MessageList, {
      props: { messages: [question, onlyThought], unanswered: true, canRetry: true, ...callbacks },
    })

    expect(screen.getByText(en.chat.interrupted)).toBeDefined()
    expect(screen.queryByText(en.chat.noReply)).toBeNull()
    await userEvent.click(screen.getByRole('button', { name: en.chat.retry }))

    expect(callbacks.onRetry).toHaveBeenCalledOnce()
  })

  it('cannot be tried again while nothing can write the reply', () => {
    render(MessageList, {
      props: { messages: [question], unanswered: true, canRetry: false, ...callbacks },
    })

    expect(screen.getByRole('button', { name: en.chat.retry })).toHaveProperty('disabled', true)
  })

  it('offers it for the last message only', () => {
    const { rerender } = render(MessageList, {
      props: { messages: [question, question], unanswered: true, canRetry: true, ...callbacks },
    })
    expect(screen.getAllByRole('button', { name: en.chat.retry })).toHaveLength(1)

    void rerender({ messages: [question, message('assistant', 'Hi')], unanswered: false })
    return vi.waitFor(() => expect(screen.queryByRole('button')).toBeNull())
  })
})
