import { fireEvent, render, screen } from '@testing-library/svelte'
import userEvent from '@testing-library/user-event'
import { beforeEach, describe, expect, it, vi } from 'vitest'

import { en } from '../i18n/en'
import { i18n } from '../i18n'
import Composer from './Composer.svelte'

beforeEach(() => {
  i18n.locale = 'en'
})

function renderComposer({
  enabled = true,
  generating = false,
  thinking = null as boolean | null,
} = {}) {
  const onSend = vi.fn<(text: string) => void>()
  const onStop = vi.fn<() => void>()
  const onThinking = vi.fn<(thinking: boolean) => void>()
  const result = render(Composer, {
    props: { enabled, generating, thinking, onSend, onStop, onThinking },
  })
  const field = screen.getByRole('textbox', { name: en.chat.message })
  return { ...result, field, onSend, onStop, onThinking }
}

describe('writing a message', () => {
  it('sends it with Enter and empties the field', async () => {
    const { field, onSend } = renderComposer()

    await userEvent.type(field, 'Bonjour{Enter}')

    expect(onSend).toHaveBeenCalledWith('Bonjour')
    expect(field).toHaveProperty('value', '')
  })

  it('adds a line with Shift+Enter instead of sending', async () => {
    const { field, onSend } = renderComposer()

    await userEvent.type(field, 'first{Shift>}{Enter}{/Shift}second')

    expect(onSend).not.toHaveBeenCalled()
    expect(field).toHaveProperty('value', 'first\nsecond')

    await userEvent.type(field, '{Enter}')
    expect(onSend).toHaveBeenCalledWith('first\nsecond')
  })

  it('sends nothing when the field holds only blanks', async () => {
    const { field, onSend } = renderComposer()

    await userEvent.type(field, '   {Enter}')

    expect(onSend).not.toHaveBeenCalled()
  })

  it('does not send while an input method is composing a character', async () => {
    const { field, onSend } = renderComposer()
    await userEvent.type(field, 'ni')

    await fireEvent.keyDown(field, { key: 'Enter', isComposing: true })

    expect(onSend).not.toHaveBeenCalled()
  })

  it('sends with the Send button too', async () => {
    const { field, onSend } = renderComposer()
    await userEvent.type(field, 'Bonjour')

    await userEvent.click(screen.getByRole('button', { name: en.chat.send }))

    expect(onSend).toHaveBeenCalledWith('Bonjour')
    expect(document.activeElement).toBe(field)
  })

  it('cannot be used before a model is ready', () => {
    const { field } = renderComposer({ enabled: false })

    expect(field).toHaveProperty('disabled', true)
    expect(field.getAttribute('placeholder')).toBe(en.chat.placeholderNoModel)
  })
})

describe('while a reply is being written', () => {
  it('shows Stop in place of Send', () => {
    renderComposer({ generating: true })

    expect(screen.getByRole('button', { name: en.chat.stop })).toBeDefined()
    expect(screen.queryByRole('button', { name: en.chat.send })).toBeNull()
  })

  it('stops the reply with the Stop button', async () => {
    const { onStop } = renderComposer({ generating: true })

    await userEvent.click(screen.getByRole('button', { name: en.chat.stop }))

    expect(onStop).toHaveBeenCalledOnce()
  })

  it('stops the reply with Escape', async () => {
    const { field, onStop } = renderComposer({ generating: true })

    await userEvent.type(field, '{Escape}')

    expect(onStop).toHaveBeenCalledOnce()
  })

  it('lets the user write the next message but not send it yet', async () => {
    const { field, onSend } = renderComposer({ generating: true })

    await userEvent.type(field, 'Et ensuite ?{Enter}')

    expect(onSend).not.toHaveBeenCalled()
    expect(field).toHaveProperty('value', 'Et ensuite ?')
  })

  it('gives the focus back to the field once the Stop button goes away', async () => {
    const { field, rerender } = renderComposer({ generating: true })
    await userEvent.click(screen.getByRole('button', { name: en.chat.stop }))

    await rerender({ generating: false })

    expect(screen.getByRole('button', { name: en.chat.send })).toBeDefined()
    expect(document.activeElement).toBe(field)
  })
})

describe('the switch of the model’s reasoning', () => {
  const theSwitch = () => screen.queryByRole('switch', { name: en.chat.reasoning })

  it('is not there when the model cannot be told not to think', () => {
    renderComposer({ thinking: null })

    expect(theSwitch()).toBeNull()
  })

  it('shows the choice and asks for the other one', async () => {
    const { onThinking, rerender } = renderComposer({ thinking: true })
    expect(theSwitch()).toHaveProperty('checked', true)

    await userEvent.click(theSwitch() as HTMLElement)
    expect(onThinking).toHaveBeenLastCalledWith(false)

    await rerender({ thinking: false })
    expect(theSwitch()).toHaveProperty('checked', false)
    await userEvent.click(theSwitch() as HTMLElement)
    expect(onThinking).toHaveBeenLastCalledWith(true)
  })
})
