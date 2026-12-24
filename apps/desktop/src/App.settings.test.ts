// The settings screen, as the user goes through it to give LibrIA the token
// of their Hugging Face account, against a fake worker and a fake Hugging
// Face.

import { render, screen, waitFor, within } from '@testing-library/svelte'
import userEvent from '@testing-library/user-event'
import { beforeEach, describe, expect, it } from 'vitest'

import App from './App.svelte'
import { i18n } from './lib/i18n'
import { en } from './lib/i18n/en'
import {
  FakeBackend,
  fileChoice,
  ggufOffer,
  NOT_JUDGED,
  remoteModel,
  TOKEN_PAGES,
  unusable,
} from './lib/testing/fake-backend'

const TOKEN = 'hf_not_a_real_one'
const NICO = { name: 'nico', readsGated: true }
const LLAMA = remoteModel('meta-llama/Llama-3.2-1B-Instruct-GGUF', {
  gated: true,
  offers: [ggufOffer('llama', unusable('token_missing'))],
})
const FILE = fileChoice('llama-3.2-1b-instruct-q4_k_m.gguf', 800_000_000)

let backend: FakeBackend

beforeEach(() => {
  i18n.locale = 'en'
  backend = new FakeBackend()
  backend.accounts.set(TOKEN, NICO)
  backend.catalogue = [LLAMA]
  backend.repositoryFiles.set(LLAMA.repository, {
    availableMemory: 8_000_000_000,
    files: [FILE],
    suggestion: { kind: 'not_known' },
    setAside: [],
  })
})

/** A matcher for an accessible name that contains `text`. */
const containing = (text: string) => (name: string) => name.includes(text)

function button(name: string): HTMLButtonElement {
  return screen.getByRole('button', { name })
}

function field(): HTMLInputElement {
  return screen.getByLabelText(en.settings.token)
}

async function openSettings(): Promise<void> {
  render(App, { props: { backend } })
  await userEvent.click(button(en.settings.open))
  await waitFor(() => expect(screen.queryByText(en.settings.readingAccount)).toBeNull())
}

/** Opens the settings with a token kept. */
async function openWithToken(account = NICO): Promise<void> {
  backend.keptToken = { token: TOKEN, account }
  backend.accounts.set(TOKEN, account)
  await openSettings()
}

async function paste(token: string): Promise<void> {
  await userEvent.click(field())
  await userEvent.paste(token)
  await userEvent.click(button(en.settings.checkAndSave))
}

describe('the settings screen', () => {
  it('opens from the top bar, in place of the conversations, and goes back', async () => {
    await openSettings()

    expect(screen.getByRole('heading', { name: en.settings.title })).toBeDefined()
    expect(screen.queryByRole('textbox', { name: en.chat.message })).toBeNull()

    await userEvent.click(button(en.models.back))
    expect(screen.getByRole('textbox', { name: en.chat.message })).toBeDefined()

    await userEvent.click(button(en.settings.open))
    await userEvent.keyboard('{Escape}')
    expect(screen.queryByRole('heading', { name: en.settings.title })).toBeNull()
  })

  it('goes back to the models when it was opened from them', async () => {
    render(App, { props: { backend } })
    await userEvent.click(button(en.models.open))
    await userEvent.click(button(en.settings.open))

    await userEvent.click(button(en.settings.backToModels))

    expect(screen.getByRole('heading', { name: en.models.title })).toBeDefined()
  })
})

describe('giving a token', () => {
  it('explains what it is for, that read-only is enough, and where to make one', async () => {
    await openSettings()

    expect(screen.getByText(en.settings.accountIntro)).toBeDefined()
    expect(screen.getByText(en.settings.kept)).toBeDefined()
    const readOnly = screen.getByText(en.settings.readOnly, { exact: false })
    await userEvent.click(within(readOnly).getByRole('button', { name: en.settings.createToken }))
    expect(backend.opened).toEqual([TOKEN_PAGES.create])
    expect(backend.tokenChecks).toBe(0)
  })

  it('hides what is pasted, then shows the account and never the token again', async () => {
    await openSettings()
    expect(field().type).toBe('password')
    expect(button(en.settings.checkAndSave).disabled).toBe(true)

    await paste(TOKEN)

    expect(await screen.findByText(NICO.name)).toBeDefined()
    expect(backend.keptToken?.token).toBe(TOKEN)
    expect(screen.queryByLabelText(en.settings.token)).toBeNull()
    expect(document.body.innerHTML).not.toContain(TOKEN)
  })

  it('says when Hugging Face refuses it, or cannot be asked, and that nothing was saved', async () => {
    await openSettings()

    await paste('hf_unknown')

    let alert = await screen.findByRole('alert')
    expect(alert.textContent).toContain(en.settings.refusedOnSave)
    expect(alert.textContent).toContain(en.settings.notSaved)
    // What was pasted stays, to be corrected.
    expect(field().value).toBe('hf_unknown')

    backend.accountsFailure = 'offline'
    await userEvent.click(button(en.settings.checkAndSave))

    await waitFor(() =>
      expect(screen.getByRole('alert').textContent).toContain(en.errors.offline),
    )
    alert = screen.getByRole('alert')
    expect(alert.textContent).toContain(en.settings.notSaved)
    expect(backend.keptToken).toBeNull()
  })

  it('cannot be done without a keychain, which it says', async () => {
    backend.keychainFailure = 'keychain_unavailable'
    await openSettings()

    expect(screen.getByRole('alert').textContent).toContain(en.errors.keychain_unavailable)
    expect(field().disabled).toBe(true)
    expect(button(en.settings.checkAndSave).disabled).toBe(true)
    // It comes back only with a new start of LibrIA.
    expect(screen.queryByRole('button', { name: en.models.tryAgain })).toBeNull()
  })

  it('waits for a locked keychain to be unlocked', async () => {
    backend.keptToken = { token: TOKEN, account: NICO }
    backend.keychainFailure = 'keychain_locked'
    await openSettings()
    expect(screen.getByRole('alert').textContent).toContain(en.errors.keychain_locked)
    expect(field().disabled).toBe(true)

    backend.keychainFailure = null
    await userEvent.click(button(en.models.tryAgain))

    expect(await screen.findByText(NICO.name)).toBeDefined()
  })
})

describe('with a token kept', () => {
  it('shows the account without asking Hugging Face, until the user asks', async () => {
    await openWithToken()

    expect(screen.getByText(NICO.name)).toBeDefined()
    expect(backend.tokenChecks).toBe(0)

    await userEvent.click(button(en.settings.checkAgain))

    expect(await screen.findByText(en.settings.accepted)).toBeDefined()
    expect(backend.tokenChecks).toBe(1)
  })

  it('says when Hugging Face refuses it, and asks for another one', async () => {
    await openWithToken()
    backend.accounts.clear()

    await userEvent.click(button(en.settings.checkAgain))

    expect(await screen.findByText(en.settings.refusedSince(NICO.name))).toBeDefined()
    expect(field()).toBeDefined()
    expect(button(en.settings.deleteToken)).toBeDefined()
  })

  it('says when it may not read gated models, and where to change that', async () => {
    await openWithToken({ name: 'nico', readsGated: false })

    expect(screen.getByText(en.settings.cannotReadGated, { exact: false })).toBeDefined()
    await userEvent.click(button(en.settings.manageTokens))
    expect(backend.opened).toEqual([TOKEN_PAGES.manage])
  })

  it('is deleted once confirmed, and says it stays valid on Hugging Face', async () => {
    await openWithToken()

    await userEvent.click(button(en.settings.deleteToken))
    let dialog = screen.getByRole('alertdialog')
    expect(dialog.textContent).toContain(en.settings.deleteStillValid)
    await userEvent.click(within(dialog).getByRole('button', { name: en.settings.manageTokens }))
    expect(backend.opened).toEqual([TOKEN_PAGES.manage])
    await userEvent.click(within(dialog).getByRole('button', { name: en.settings.cancel }))
    expect(backend.keptToken).not.toBeNull()

    await userEvent.click(button(en.settings.deleteToken))
    dialog = screen.getByRole('alertdialog')
    await userEvent.click(within(dialog).getByRole('button', { name: en.settings.deleteToken }))

    await waitFor(() => expect(backend.keptToken).toBeNull())
    expect(await screen.findByLabelText(en.settings.token)).toBeDefined()
  })
})

describe('a gated repository', () => {
  async function openLlama(): Promise<void> {
    render(App, { props: { backend } })
    await userEvent.click(button(en.models.open))
    await userEvent.click(screen.getByRole('tab', { name: en.models.discover }))
    await userEvent.click(await screen.findByRole('button', { name: containing(LLAMA.repository) }))
  }

  it('says that a token is missing before any download, and is asked again once given one', async () => {
    backend.filesFailure = 'token_missing'
    await openLlama()

    expect(await screen.findByText(en.errors.token_missing)).toBeDefined()
    expect(screen.queryByRole('button', { name: en.models.downloadNamed(FILE.name) })).toBeNull()
    await userEvent.click(button(en.models.openSettings))

    await screen.findByLabelText(en.settings.token)
    backend.filesFailure = null
    await paste(TOKEN)
    await screen.findByText(NICO.name)
    await userEvent.click(button(en.settings.backToModels))

    expect(
      await screen.findByRole('button', { name: en.models.downloadNamed(FILE.name) }),
    ).toBeDefined()
  })

  it('leads to its page when its terms are not accepted, and is tried again', async () => {
    backend.filesFailure = 'terms_not_accepted'
    await openLlama()

    expect(await screen.findByText(en.errors.terms_not_accepted)).toBeDefined()
    await userEvent.click(button(en.models.readTerms))
    expect(backend.opened).toEqual([LLAMA.pageUrl])

    backend.filesFailure = null
    await userEvent.click(button(en.models.tryAgain))
    expect(await screen.findByText(FILE.name)).toBeDefined()
  })

  it('LibrIA could not run anyway says so, and asks for nothing', async () => {
    const mamba = unusable('unsupported_architecture', { name: 'mamba' })
    backend.catalogue = [{ ...LLAMA, offers: [ggufOffer('mamba', mamba)] }]
    backend.filesFailure = 'token_missing'
    await openLlama()

    expect(
      await screen.findByText(en.models.unsupportedArchitectureShort('mamba')),
    ).toBeDefined()
    expect(screen.queryByText(en.errors.token_missing)).toBeNull()
    expect(screen.queryByRole('button', { name: en.models.openSettings })).toBeNull()
  })

  it('is marked as gated in the results when only opening it tells the access', async () => {
    backend.catalogue = [{ ...LLAMA, offers: [ggufOffer('llama', NOT_JUDGED)] }]
    render(App, { props: { backend } })
    await userEvent.click(button(en.models.open))
    await userEvent.click(screen.getByRole('tab', { name: en.models.discover }))

    const row = await screen.findByRole('button', { name: containing(LLAMA.repository) })

    expect(within(row).getByText(en.models.gated).title).toBe(en.models.gatedToOpen)
    expect(within(row).queryByText(en.models.notJudged)).toBeNull()
  })
})
