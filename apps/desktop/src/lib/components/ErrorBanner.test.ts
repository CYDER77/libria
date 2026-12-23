import { render, screen } from '@testing-library/svelte'
import userEvent from '@testing-library/user-event'
import { beforeEach, describe, expect, it, vi } from 'vitest'

import { failureOf, type Failure } from '../api'
import { i18n } from '../i18n'
import { en } from '../i18n/en'
import ErrorBanner from './ErrorBanner.svelte'

const DETAILS = "llama.cpp b13368 (llama-server), exit status: 1\ntensor 'blk.5' not found"

function renderBanner(failure: Failure, onCopy = vi.fn(() => Promise.resolve())) {
  const onDismiss = vi.fn<() => void>()
  const result = render(ErrorBanner, { props: { failure, onDismiss, onCopy } })
  return { ...result, onDismiss, onCopy }
}

/** The technical details' box, or null when there is none. */
function box(): HTMLDetailsElement | null {
  return document.querySelector('details')
}

beforeEach(() => {
  i18n.locale = 'en'
})

describe('the error banner', () => {
  it('says what failed, and can be dismissed', async () => {
    const { onDismiss } = renderBanner(failureOf('damaged_file'))

    expect(screen.getByRole('alert').textContent).toContain(en.errors.damaged_file)
    await userEvent.click(screen.getByRole('button', { name: en.common.dismiss }))

    expect(onDismiss).toHaveBeenCalledOnce()
  })

  it('has no technical details when there are none', () => {
    renderBanner(failureOf('damaged_file'))

    expect(box()).toBeNull()
  })

  it('keeps the technical details folded until they are asked for', async () => {
    renderBanner(failureOf({ code: 'incomplete_model', details: DETAILS }))

    expect(box()?.open).toBe(false)
    await userEvent.click(screen.getByText(en.common.technicalDetails))

    expect(box()?.open).toBe(true)
    expect(box()?.querySelector('pre')?.textContent).toBe(DETAILS)
  })

  it('copies the technical details, and says so', async () => {
    const { onCopy } = renderBanner(failureOf({ code: 'incomplete_model', details: DETAILS }))
    await userEvent.click(screen.getByText(en.common.technicalDetails))

    await userEvent.click(screen.getByRole('button', { name: en.code.copy }))

    expect(onCopy).toHaveBeenCalledExactlyOnceWith(DETAILS)
    expect(await screen.findByRole('button', { name: en.code.copied })).toBeDefined()
  })

  it('says when the details could not be copied', async () => {
    const refused = vi.fn(() => Promise.reject(new Error('no clipboard')))
    renderBanner(failureOf({ code: 'incomplete_model', details: DETAILS }), refused)
    await userEvent.click(screen.getByText(en.common.technicalDetails))

    await userEvent.click(screen.getByRole('button', { name: en.code.copy }))

    expect(await screen.findByRole('button', { name: en.code.copyFailed })).toBeDefined()
  })

  it('folds the details again for another failure', async () => {
    const { rerender } = renderBanner(failureOf({ code: 'incomplete_model', details: DETAILS }))
    await userEvent.click(screen.getByText(en.common.technicalDetails))

    await rerender({ failure: failureOf({ code: 'damaged_file', details: 'another' }) })

    expect(box()?.open).toBe(false)
  })

  it('shows what the engine said as text, never as HTML', async () => {
    renderBanner(failureOf({ code: 'engine_failure', details: '<img src=x onerror=alert(1)>' }))

    expect(document.querySelector('img')).toBeNull()
    expect(box()?.querySelector('pre')?.textContent).toBe('<img src=x onerror=alert(1)>')
  })
})
