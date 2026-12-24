import { fireEvent, render, screen } from '@testing-library/svelte'
import userEvent from '@testing-library/user-event'
import { beforeEach, describe, expect, it, vi } from 'vitest'

import { USUAL_THINKING, type ThinkingChoice, type ThinkingControls } from '../api'
import { en } from '../i18n/en'
import { i18n } from '../i18n'
import Composer from './Composer.svelte'

beforeEach(() => {
  i18n.locale = 'en'
})

function renderComposer({
  enabled = true,
  generating = false,
  controls = null as ThinkingControls | null,
} = {}) {
  const onSend = vi.fn<(text: string) => void>()
  const onStop = vi.fn<() => void>()
  const onThinking = vi.fn<(thinking: ThinkingChoice) => void>()
  const result = render(Composer, {
    props: { enabled, generating, thinking: USUAL_THINKING, controls, onSend, onStop, onThinking },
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

describe('choosing how the model thinks', () => {
  /** What Muse Glimmer lets the user choose. */
  const levels: ThinkingControls = {
    canBeTurnedOff: false,
    canBeEnded: true,
    efforts: ['low', 'medium', 'high'],
    limits: [
      { limit: 'short', tokens: 1_024 },
      { limit: 'medium', tokens: 2_048 },
      { limit: 'long', tokens: 4_096 },
    ],
  }
  const nothing: ThinkingControls = {
    canBeTurnedOff: false,
    canBeEnded: false,
    efforts: [],
    limits: [],
  }
  const theSwitch = () => screen.queryByRole('switch', { name: en.chat.reasoning })
  const effort = () => screen.queryByRole('combobox', { name: en.chat.effort })
  const limit = () => screen.queryByRole('combobox', { name: en.chat.limit })

  it('is not offered without a model, or for one that cannot be told', async () => {
    const { rerender } = renderComposer({ controls: null })
    expect(screen.queryByText(en.chat.reasoning)).toBeNull()

    await rerender({ controls: nothing })

    expect(screen.queryByText(en.chat.reasoning)).toBeNull()
  })

  it('shows whether it thinks and asks for the other choice', async () => {
    const controls = { ...nothing, canBeTurnedOff: true }
    const { onThinking, rerender } = renderComposer({ controls })
    expect(theSwitch()).toHaveProperty('checked', true)

    await userEvent.click(theSwitch() as HTMLElement)
    expect(onThinking).toHaveBeenLastCalledWith({ ...USUAL_THINKING, enabled: false })

    await rerender({ thinking: { ...USUAL_THINKING, enabled: false } })
    expect(theSwitch()).toHaveProperty('checked', false)
    await userEvent.click(theSwitch() as HTMLElement)
    expect(onThinking).toHaveBeenLastCalledWith(USUAL_THINKING)
  })

  it('lets the user choose how hard and how long, in words', async () => {
    const { onThinking } = renderComposer({ controls: levels })
    expect(theSwitch()).toBeNull()
    expect(screen.getByText(en.chat.reasoning)).toBeDefined()
    expect(effort()).toHaveProperty('value', 'low')
    expect(limit()).toHaveProperty('value', 'medium')
    expect(limit()?.getAttribute('title')).toContain('2,048')

    await userEvent.selectOptions(effort() as HTMLElement, en.chat.efforts.high)
    expect(onThinking).toHaveBeenLastCalledWith({ ...USUAL_THINKING, effort: 'high' })
    await userEvent.selectOptions(limit() as HTMLElement, en.chat.limits.long)
    expect(onThinking).toHaveBeenLastCalledWith({ ...USUAL_THINKING, limit: 'long' })
  })

  it('offers only what the model knows', () => {
    renderComposer({ controls: { ...levels, efforts: ['low', 'high'], limits: [] } })

    const offered = [...(effort() as HTMLSelectElement).options].map((option) => option.value)
    expect(offered).toEqual(['low', 'high'])
    expect(limit()).toBeNull()
  })

  it('offers no effort when the model knows a single one', () => {
    renderComposer({ controls: { ...levels, efforts: ['high'] } })

    expect(effort()).toBeNull()
  })

  it('shows the nearest effort the model knows, the one it will be asked for', () => {
    renderComposer({ controls: { ...levels, efforts: ['medium', 'high'] } })

    expect(effort()).toHaveProperty('value', 'medium')
  })

  it('hides both once the model is told not to think', async () => {
    const { rerender } = renderComposer({ controls: { ...levels, canBeTurnedOff: true } })
    expect(effort()).not.toBeNull()

    await rerender({ thinking: { ...USUAL_THINKING, enabled: false } })

    expect(effort()).toBeNull()
    expect(limit()).toBeNull()
  })
})
