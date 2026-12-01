import { render, screen, within } from '@testing-library/svelte'
import userEvent from '@testing-library/user-event'
import { beforeEach, describe, expect, it, vi } from 'vitest'

import type { ConversationSummary, GenerationState } from '../api'
import { i18n } from '../i18n'
import { en } from '../i18n/en'
import Sidebar from './Sidebar.svelte'

beforeEach(() => {
  i18n.locale = 'en'
})

// 1 December 2026, 15:30, local time.
const NOW = new Date(2026, 11, 1, 15, 30)

function conversation(
  id: string,
  title: string | null,
  updatedAt: Date = NOW,
  state: GenerationState = 'idle',
): ConversationSummary {
  return { id, title, updatedAt: updatedAt.getTime(), state }
}

function renderSidebar({
  conversations = [] as ConversationSummary[],
  openId = null as string | null,
  apple = false,
} = {}) {
  const callbacks = {
    onNew: vi.fn<() => void>(),
    onOpen: vi.fn<(id: string) => void>(),
    onRename: vi.fn<(id: string, title: string) => void>(),
    onDelete: vi.fn<(conversation: ConversationSummary) => void>(),
  }
  const result = render(Sidebar, {
    props: { conversations, openId, now: NOW, apple, ...callbacks },
  })
  return { ...result, ...callbacks }
}

/** The titles listed under the heading `day`, in order. */
function titlesUnder(day: string): string[] {
  return within(screen.getByRole('list', { name: day }))
    .getAllByRole('listitem')
    .map((item) => item.querySelector('.title')?.textContent ?? '')
}

/** The list item of the conversation titled `title`. */
function row(title: string): HTMLElement {
  const item = screen
    .getAllByRole('listitem')
    .find((candidate) => candidate.querySelector('.title')?.textContent === title)
  if (item === undefined) {
    throw new Error(`no conversation titled ${title}`)
  }
  return item
}

/** The button that opens the conversation of `item`. */
function opener(item: HTMLElement): HTMLElement {
  const button = item.querySelector<HTMLElement>('button.open')
  if (button === null) {
    throw new Error('the row has no button to open it')
  }
  return button
}

describe('the list of conversations', () => {
  it('groups the conversations by day, in the order given', () => {
    renderSidebar({
      conversations: [
        conversation('a', 'Crêpes', new Date(2026, 11, 1, 15, 0)),
        conversation('b', 'Trip', new Date(2026, 11, 1, 9, 0)),
        conversation('c', 'Rust', new Date(2026, 10, 30, 20, 0)),
        conversation('d', 'Gifts', new Date(2026, 9, 2)),
      ],
    })

    const headings = screen.getAllByRole('heading').map((heading) => heading.textContent)
    expect(headings).toEqual([
      en.conversations.today,
      en.conversations.yesterday,
      en.conversations.earlier,
    ])
    expect(titlesUnder(en.conversations.today)).toEqual(['Crêpes', 'Trip'])
    expect(titlesUnder(en.conversations.yesterday)).toEqual(['Rust'])
    expect(titlesUnder(en.conversations.earlier)).toEqual(['Gifts'])
  })

  it('says when there is no conversation yet', () => {
    renderSidebar()

    expect(screen.getByText(en.conversations.none)).toBeDefined()
    expect(screen.queryByRole('heading')).toBeNull()
  })

  it('names a conversation with no title yet as a new one', () => {
    renderSidebar({ conversations: [conversation('a', null)] })

    expect(titlesUnder(en.conversations.today)).toEqual([en.conversations.untitled])
  })

  it('marks the conversation on screen', () => {
    renderSidebar({
      conversations: [conversation('a', 'Crêpes'), conversation('b', 'Trip')],
      openId: 'b',
    })

    expect(opener(row('Trip')).getAttribute('aria-current')).toBe('page')
    expect(opener(row('Crêpes')).hasAttribute('aria-current')).toBe(false)
  })

  it('opens the conversation chosen', async () => {
    const { onOpen } = renderSidebar({ conversations: [conversation('a', 'Crêpes')] })

    await userEvent.click(opener(row('Crêpes')))

    expect(onOpen).toHaveBeenCalledWith('a')
  })

  it('shows which reply waits and which is being written', () => {
    renderSidebar({
      conversations: [
        conversation('a', 'Crêpes', NOW, 'generating'),
        conversation('b', 'Trip', NOW, 'queued'),
        conversation('c', 'Rust', NOW, 'idle'),
      ],
    })

    expect(within(row('Crêpes')).getByText(en.conversations.generating)).toBeDefined()
    expect(within(row('Trip')).getByText(en.conversations.queued)).toBeDefined()
    expect(within(row('Rust')).queryByText(en.conversations.generating)).toBeNull()
    expect(within(row('Rust')).queryByText(en.conversations.queued)).toBeNull()
  })
})

describe('the New conversation button', () => {
  it('starts a new conversation and shows its shortcut', async () => {
    const { onNew } = renderSidebar()
    const button = screen.getByRole('button', { name: en.conversations.new })

    await userEvent.click(button)

    expect(onNew).toHaveBeenCalledOnce()
    expect(button.getAttribute('title')).toBe(en.conversations.newWithShortcut('Ctrl+N'))
    expect(button.getAttribute('aria-keyshortcuts')).toBe('Control+N')
  })

  it('shows the Command key on Apple systems', () => {
    renderSidebar({ apple: true })
    const button = screen.getByRole('button', { name: en.conversations.new })

    expect(button.getAttribute('title')).toBe(en.conversations.newWithShortcut('⌘N'))
    expect(button.getAttribute('aria-keyshortcuts')).toBe('Meta+N')
  })
})

describe('renaming a conversation in place', () => {
  async function startRenaming() {
    const rendered = renderSidebar({ conversations: [conversation('a', 'Crêpes')] })
    await userEvent.click(screen.getByRole('button', { name: en.conversations.rename('Crêpes') }))
    const field = screen.getByRole<HTMLInputElement>('textbox', {
      name: en.conversations.titleField,
    })
    return { ...rendered, field }
  }

  it('turns the title into a field holding it, ready to be typed over', async () => {
    const { field } = await startRenaming()

    expect(field.value).toBe('Crêpes')
    expect(document.activeElement).toBe(field)
    expect(field.selectionStart).toBe(0)
    expect(field.selectionEnd).toBe('Crêpes'.length)
    expect(field.maxLength).toBe(80)
  })

  it('saves the new title with Enter, once, and gives the focus back to the row', async () => {
    const { field, onRename } = await startRenaming()

    await userEvent.clear(field)
    await userEvent.type(field, 'Pancakes{Enter}')

    expect(onRename).toHaveBeenCalledExactlyOnceWith('a', 'Pancakes')
    expect(screen.queryByRole('textbox')).toBeNull()
    expect(document.activeElement).toBe(opener(row('Crêpes')))
  })

  it('saves the new title when the field loses the focus', async () => {
    const { field, onRename } = await startRenaming()

    await userEvent.clear(field)
    await userEvent.type(field, 'Pancakes')
    await userEvent.click(document.body)

    expect(onRename).toHaveBeenCalledExactlyOnceWith('a', 'Pancakes')
    expect(screen.queryByRole('textbox')).toBeNull()
  })

  it('keeps the title with Escape', async () => {
    const { field, onRename } = await startRenaming()

    await userEvent.type(field, ' and more{Escape}')

    expect(onRename).not.toHaveBeenCalled()
    expect(screen.queryByRole('textbox')).toBeNull()
    expect(row('Crêpes')).toBeDefined()
  })

  it('starts with a double click on the title, or F2 on the row', async () => {
    renderSidebar({ conversations: [conversation('a', 'Crêpes')] })

    await userEvent.dblClick(opener(row('Crêpes')))
    expect(screen.getByRole('textbox', { name: en.conversations.titleField })).toBeDefined()

    await userEvent.keyboard('{Escape}')
    opener(row('Crêpes')).focus()
    await userEvent.keyboard('{F2}')
    expect(screen.getByRole('textbox', { name: en.conversations.titleField })).toBeDefined()
  })

  it('starts empty for a conversation with no title yet', async () => {
    renderSidebar({ conversations: [conversation('a', null)] })

    await userEvent.click(
      screen.getByRole('button', { name: en.conversations.rename(en.conversations.untitled) }),
    )

    expect(screen.getByRole<HTMLInputElement>('textbox').value).toBe('')
  })
})

describe('deleting a conversation', () => {
  it('asks for it, and deletes nothing by itself', async () => {
    const crepes = conversation('a', 'Crêpes')
    const { onDelete, onOpen } = renderSidebar({ conversations: [crepes] })

    await userEvent.click(screen.getByRole('button', { name: en.conversations.delete('Crêpes') }))

    expect(onDelete).toHaveBeenCalledExactlyOnceWith(crepes)
    expect(onOpen).not.toHaveBeenCalled()
  })
})
