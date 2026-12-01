import { render, screen, within } from '@testing-library/svelte'
import userEvent from '@testing-library/user-event'
import { beforeEach, describe, expect, it } from 'vitest'

import App from './App.svelte'
import { i18n, type Locale } from './lib/i18n'
import { en } from './lib/i18n/en'
import { fr } from './lib/i18n/fr'
import { CONVERSATION_ID, FakeBackend } from './lib/testing/fake-backend'

const MODEL_FILE = 'qwen2.5-0.5b-instruct-q4_k_m.gguf'

let backend: FakeBackend

beforeEach(() => {
  i18n.locale = 'en'
  backend = new FakeBackend()
})

function renderApp() {
  return render(App, { props: { backend } })
}

async function loadModel() {
  await userEvent.click(screen.getByRole('button', { name: en.model.choose }))
  backend.finishLoading()
  await screen.findByText(en.model.ready)
}

function messages(): HTMLElement[] {
  return within(screen.getByRole('log')).getAllByRole('listitem')
}

describe('choosing a model', () => {
  it('invites the user to choose a .gguf file', () => {
    renderApp()

    expect(screen.getByRole('heading', { name: en.model.emptyTitle })).toBeDefined()
    expect(screen.getByRole('button', { name: en.model.choose })).toBeDefined()
  })

  it('shows the model loading, then its name', async () => {
    renderApp()

    await userEvent.click(screen.getByRole('button', { name: en.model.choose }))

    expect(screen.getByRole('status').textContent).toContain(en.model.loading(MODEL_FILE))

    backend.finishLoading()

    expect(await screen.findByText(en.model.ready)).toBeDefined()
    expect(screen.getByRole('banner').textContent).toContain(MODEL_FILE)
    expect(screen.getByRole('button', { name: en.model.change })).toBeDefined()
  })

  it('translates the reason a model could not be loaded, and lets it be dismissed', async () => {
    renderApp()
    await userEvent.click(screen.getByRole('button', { name: en.model.choose }))

    backend.failLoading('missing_chat_template')

    const alert = await screen.findByRole('alert')
    expect(alert.textContent).toContain(en.errors.missing_chat_template)

    await userEvent.click(within(alert).getByRole('button', { name: en.common.dismiss }))
    expect(screen.queryByRole('alert')).toBeNull()
  })
})

describe('chatting', () => {
  beforeEach(async () => {
    renderApp()
    await loadModel()
  })

  it('streams the reply into the last message of the list', async () => {
    await userEvent.type(screen.getByRole('textbox', { name: en.chat.message }), 'Bonjour{Enter}')

    backend.emit('Bon')
    backend.emit('jour !')

    const items = await screen.findAllByRole('listitem')
    expect(items).toHaveLength(2)
    expect(items[0].textContent).toContain('Bonjour')
    expect(await within(items[1]).findByText('Bonjour !')).toBeDefined()
    expect(screen.getByRole('button', { name: en.chat.stop })).toBeDefined()
  })

  it('shows the user message as written, not as Markdown', async () => {
    await userEvent.type(
      screen.getByRole('textbox', { name: en.chat.message }),
      '**not bold**{Enter}',
    )

    const [userMessage] = messages()
    expect(userMessage.textContent).toContain('**not bold**')
    expect(userMessage.querySelector('strong')).toBeNull()
  })

  it('marks a reply stopped before the end', async () => {
    await userEvent.type(screen.getByRole('textbox', { name: en.chat.message }), 'Raconte{Enter}')
    backend.emit('Il était une fois')

    await userEvent.click(screen.getByRole('button', { name: en.chat.stop }))
    expect(backend.stops).toEqual([CONVERSATION_ID])
    backend.finishReply({ interrupted: true })

    expect(await screen.findByText(en.chat.interrupted)).toBeDefined()
    expect(screen.getByRole('button', { name: en.chat.send })).toBeDefined()
  })

  it('opens links and copies code through the backend', async () => {
    await userEvent.type(screen.getByRole('textbox', { name: en.chat.message }), 'Code ?{Enter}')
    backend.emit('See [docs](https://example.com).\n\n```sh\nls\n```')
    backend.finishReply()

    await userEvent.click(await screen.findByRole('link', { name: 'docs' }))
    await userEvent.click(screen.getByRole('button', { name: en.code.copy }))

    expect(backend.opened).toEqual(['https://example.com'])
    expect(backend.copied).toEqual(['ls'])
  })
})

describe('languages', () => {
  it.each<[Locale, typeof en]>([
    ['en', en],
    ['fr', fr],
  ])('renders the screen in %s', (locale, texts) => {
    i18n.locale = locale

    renderApp()

    expect(screen.getByRole('heading', { name: texts.model.emptyTitle })).toBeDefined()
    expect(screen.getByRole('button', { name: texts.model.choose })).toBeDefined()
    expect(screen.getByRole('textbox', { name: texts.chat.message })).toBeDefined()
    expect(screen.getByText(texts.chat.hint)).toBeDefined()
  })

  it('switches language from the language switch', async () => {
    renderApp()

    await userEvent.click(screen.getByRole('button', { name: 'Français' }))

    expect(screen.getByRole('heading', { name: fr.model.emptyTitle })).toBeDefined()
    expect(screen.getByRole('button', { name: 'Français' }).getAttribute('aria-pressed')).toBe(
      'true',
    )
    expect(document.documentElement.lang).toBe('fr')
  })

  it('translates an error code in the current language', async () => {
    renderApp()
    await userEvent.click(screen.getByRole('button', { name: en.model.choose }))
    backend.failLoading('unsupported_format')
    expect((await screen.findByRole('alert')).textContent).toContain(en.errors.unsupported_format)

    await userEvent.click(screen.getByRole('button', { name: 'Français' }))

    expect(screen.getByRole('alert').textContent).toContain(fr.errors.unsupported_format)
  })
})
