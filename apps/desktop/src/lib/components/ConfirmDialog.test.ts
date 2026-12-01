import { render, screen } from '@testing-library/svelte'
import userEvent from '@testing-library/user-event'
import { describe, expect, it, vi } from 'vitest'

import ConfirmDialog from './ConfirmDialog.svelte'

function renderDialog() {
  const onConfirm = vi.fn<() => void>()
  const onCancel = vi.fn<() => void>()
  const trigger = document.createElement('button')
  document.body.append(trigger)
  trigger.focus()
  const result = render(ConfirmDialog, {
    props: {
      question: 'Delete this conversation?',
      details: ['“Crêpes” will be deleted for good.', 'Its reply in progress will be stopped.'],
      confirm: 'Delete',
      cancel: 'Cancel',
      onConfirm,
      onCancel,
    },
  })
  const dialog = screen.getByRole('alertdialog', { name: 'Delete this conversation?' })
  return { ...result, dialog, trigger, onConfirm, onCancel }
}

describe('the confirmation dialog', () => {
  it('asks the question and says what will happen', () => {
    const { dialog } = renderDialog()

    expect(dialog.getAttribute('aria-modal')).toBe('true')
    expect(dialog.textContent).toContain('“Crêpes” will be deleted for good.')
    expect(dialog.textContent).toContain('Its reply in progress will be stopped.')
  })

  it('puts the focus on Cancel, so that a stray Enter loses nothing', () => {
    renderDialog()

    expect(document.activeElement).toBe(screen.getByRole('button', { name: 'Cancel' }))
  })

  it('confirms with its button', async () => {
    const { onConfirm, onCancel } = renderDialog()

    await userEvent.click(screen.getByRole('button', { name: 'Delete' }))

    expect(onConfirm).toHaveBeenCalledOnce()
    expect(onCancel).not.toHaveBeenCalled()
  })

  it('cancels with its button, Escape, or a click beside it', async () => {
    const { dialog, onConfirm, onCancel } = renderDialog()

    await userEvent.click(screen.getByRole('button', { name: 'Cancel' }))
    await userEvent.keyboard('{Escape}')
    await userEvent.click(dialog.parentElement as HTMLElement)

    expect(onCancel).toHaveBeenCalledTimes(3)
    expect(onConfirm).not.toHaveBeenCalled()
  })

  it('ignores a click inside it that is not on a button', async () => {
    const { dialog, onCancel } = renderDialog()

    await userEvent.click(dialog)

    expect(onCancel).not.toHaveBeenCalled()
  })

  it('gives the focus back to what had it once closed', () => {
    const { unmount, trigger } = renderDialog()

    unmount()

    expect(document.activeElement).toBe(trigger)
  })
})
