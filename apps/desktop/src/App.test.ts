import { render, screen, waitFor, within } from '@testing-library/svelte'
import userEvent from '@testing-library/user-event'
import { beforeEach, describe, expect, it } from 'vitest'

import App from './App.svelte'
import { i18n, type Locale } from './lib/i18n'
import { en } from './lib/i18n/en'
import { fr } from './lib/i18n/fr'
import { LAST_CONVERSATION_KEY } from './lib/chat/session.svelte'
import {
  CONVERSATION_ID,
  FakeBackend,
  importedModel,
  storedMessage,
} from './lib/testing/fake-backend'
import { setNarrowWindow } from './lib/testing/media'

const MODEL_FILE = 'qwen2.5-0.5b-instruct-q4_k_m.gguf'

let backend: FakeBackend

beforeEach(() => {
  i18n.locale = 'en'
  backend = new FakeBackend()
  backend.library = [importedModel(`/home/user/models/${MODEL_FILE}`)]
})

function renderApp() {
  return render(App, { props: { backend } })
}

/** Opens the models screen from the empty state and uses the model of the library. */
async function chooseTheModel() {
  await userEvent.click(screen.getByRole('button', { name: en.model.choose }))
  await userEvent.click(await screen.findByRole('button', { name: en.models.useNamed(MODEL_FILE) }))
}

async function loadModel() {
  await chooseTheModel()
  backend.finishLoading()
  await screen.findByText(en.model.ready)
}

function messages(): HTMLElement[] {
  return within(screen.getByRole('log')).getAllByRole('listitem')
}

/** The logo within `element`: an image that says nothing, as the name is written. */
function logoIn(element: HTMLElement): HTMLImageElement {
  return within(element).getByRole<HTMLImageElement>('presentation')
}

describe('the logo', () => {
  it('shows beside the name of the app and above the invitation', () => {
    renderApp()

    const banner = screen.getByRole('banner')
    expect(logoIn(banner).nextElementSibling?.textContent).toBe(en.app.name)
    const invitation = screen.getByRole('region', { name: en.model.emptyTitle })
    expect(logoIn(invitation).src).toBe(logoIn(banner).src)
  })

  it('leaves the invitation once a model is ready, and stays in the bar', async () => {
    renderApp()

    await loadModel()

    expect(screen.getAllByRole('presentation')).toEqual([logoIn(screen.getByRole('banner'))])
  })

  it('shows when the app opened without its conversations', async () => {
    backend.startupProblemAnswer = { problem: 'database', path: '/home/user/libria.db' }
    renderApp()

    await screen.findByRole('heading', { name: en.startup.title })

    expect(logoIn(screen.getByRole('banner')).nextElementSibling?.textContent).toBe(en.app.name)
  })
})

describe('choosing a model', () => {
  it('invites the user to choose a model', () => {
    renderApp()

    expect(screen.getByRole('heading', { name: en.model.emptyTitle })).toBeDefined()
    expect(screen.getByRole('button', { name: en.model.choose })).toBeDefined()
  })

  it('shows the model loading, then its name', async () => {
    renderApp()

    await chooseTheModel()

    expect(screen.getByRole('status').textContent).toContain(en.model.loading(MODEL_FILE))

    backend.finishLoading()

    expect(await screen.findByText(en.model.ready)).toBeDefined()
    expect(screen.getByRole('banner').textContent).toContain(MODEL_FILE)
    expect(screen.getByRole('button', { name: en.model.change })).toBeDefined()
  })

  it('gives the technical details of a failed load to copy for a bug report', async () => {
    renderApp()
    await chooseTheModel()
    backend.failLoading('incomplete_model', { details: 'tensor not found' })

    await userEvent.click(await screen.findByText(en.common.technicalDetails))
    await userEvent.click(within(screen.getByRole('alert')).getByRole('button', { name: en.code.copy }))

    expect(backend.copied).toEqual(['tensor not found'])
  })

  it('translates the reason a model could not be loaded, and lets it be dismissed', async () => {
    renderApp()
    await chooseTheModel()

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

    const items = within(await screen.findByRole('log')).getAllByRole('listitem')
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
    backend.finishReply({ interruption: { kind: 'stopped' } })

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

describe('chatting with a model that thinks', () => {
  beforeEach(async () => {
    backend.thinkingControls = {
      canBeTurnedOff: true,
      canBeEnded: true,
      efforts: ['low', 'medium', 'high'],
      limits: [
        { limit: 'short', tokens: 1_024 },
        { limit: 'medium', tokens: 2_048 },
        { limit: 'long', tokens: 4_096 },
      ],
    }
    renderApp()
    await loadModel()
  })

  it('folds the reasoning above the answer, and lets the user skip to it', async () => {
    await send('17 × 23 ?')
    backend.emit('17 × 20 = 340', { part: 'reasoning' })

    await userEvent.click(await screen.findByRole('button', { name: en.chat.skipToAnswer }))
    expect(backend.endedReasonings).toEqual([CONVERSATION_ID])
    expect(screen.getByRole('button', { name: en.chat.answerComing })).toBeDefined()
    backend.emit('391')
    backend.finishReply()

    expect(await screen.findByText('391')).toBeDefined()
    expect(screen.queryByRole('button', { name: en.chat.skipToAnswer })).toBeNull()
    expect(screen.queryByRole('button', { name: en.chat.answerComing })).toBeNull()
    expect(screen.queryByText('17 × 20 = 340')).toBeNull()
    await userEvent.click(screen.getByText(en.chat.reasoning, { selector: 'summary *' }))
    expect(await screen.findByText('17 × 20 = 340')).toBeDefined()
  })

  it('starts the conversation without reasoning when the user turned it off', async () => {
    await userEvent.click(screen.getByRole('switch', { name: en.chat.reasoning }))
    await send('17 × 23 ?')

    expect(backend.conversation().thinking.enabled).toBe(false)
    expect(screen.getByRole('switch', { name: en.chat.reasoning })).toHaveProperty('checked', false)
  })

  it('keeps the effort and the length chosen with the conversation', async () => {
    const choose = (name: string, option: string) =>
      userEvent.selectOptions(screen.getByRole('combobox', { name }), option)
    await send('17 × 23 ?')
    backend.emit('391')
    backend.finishReply()
    await choose(en.chat.effort, en.chat.efforts.high)
    await choose(en.chat.limit, en.chat.limits.short)

    expect(backend.conversation().thinking).toEqual({
      enabled: true,
      effort: 'high',
      limit: 'short',
    })
    expect(screen.getByRole('combobox', { name: en.chat.effort })).toHaveProperty('value', 'high')
  })

  it('says what to do about an empty reply, and asks for it again', async () => {
    await userEvent.click(screen.getByRole('switch', { name: en.chat.reasoning }))
    await send('Hello')
    backend.failReply('empty_reply')
    const alert = await screen.findByRole('alert')
    expect(alert.textContent).toContain(en.chat.emptyWithoutThinking)

    // As advised, the reasoning is turned on first.
    await userEvent.click(screen.getByRole('switch', { name: en.chat.reasoning }))
    expect(alert.textContent).toContain(en.chat.emptyWithLittleEffort)
    await userEvent.selectOptions(
      screen.getByRole('combobox', { name: en.chat.effort }),
      en.chat.efforts.high,
    )
    expect(alert.textContent).toContain(en.errors.empty_reply)
    await userEvent.click(await screen.findByRole('button', { name: en.chat.retry }))
    backend.emit('Hi!')
    backend.finishReply()

    expect(await screen.findByText('Hi!')).toBeDefined()
    expect(messages()).toHaveLength(2)
    expect(screen.queryByRole('alert')).toBeNull()
    expect(screen.queryByRole('button', { name: en.chat.retry })).toBeNull()
  })

  it('goes on with a reply cut by its length', async () => {
    await send('A story')
    backend.emit('Once upon')
    backend.finishReply({ interruption: { kind: 'max_tokens', tokens: 2_048 } })

    await userEvent.click(await screen.findByRole('button', { name: en.chat.continue }))
    backend.emit(' a time')
    backend.finishReply()

    expect(await screen.findByText('Once upon a time')).toBeDefined()
    expect(messages()).toHaveLength(2)
  })

  it('warns that this conversation nearly fills the model’s window, and offers a new one', async () => {
    await send('A story')
    backend.tellContextUse({
      conversationId: CONVERSATION_ID,
      tokens: 13_000,
      window: 16_384,
      nearlyFull: true,
    })
    backend.finishReply()

    const notice = await screen.findByRole('status', { name: en.chat.windowNotice })
    expect(notice.textContent).toContain(en.chat.nearlyFull('13,000', '16,384'))
    await userEvent.click(within(notice).getByRole('button', { name: en.conversations.new }))

    expect(await screen.findByText(en.model.ready)).toBeDefined()
    expect(screen.queryByRole('status', { name: en.chat.windowNotice })).toBeNull()
  })

  it('offers a new conversation when this one fills the model’s window', async () => {
    await send('A story')
    backend.emit('Once upon')
    backend.finishReply({ interruption: { kind: 'full_context', tokens: 4_096 } })

    await screen.findByText(en.chat.cutByContext('4,096'))
    await userEvent.click(
      within(screen.getByRole('log')).getByRole('button', { name: en.conversations.new }),
    )

    expect(await screen.findByText(en.model.ready)).toBeDefined()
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
    await chooseTheModel()
    backend.failLoading('unsupported_format')
    expect((await screen.findByRole('alert')).textContent).toContain(en.errors.unsupported_format)

    await userEvent.click(screen.getByRole('button', { name: 'Français' }))

    expect(screen.getByRole('alert').textContent).toContain(fr.errors.unsupported_format)
  })
})

/** The list of conversations, in the sidebar. */
function sidebar(): HTMLElement {
  return screen.getByRole('navigation', { name: en.conversations.list })
}

/** The row of the conversation titled `title` in the sidebar. */
async function row(title: string): Promise<HTMLElement> {
  const item = await waitFor(() => {
    const found = within(sidebar())
      .getAllByRole('listitem')
      .find((candidate) => candidate.querySelector('.title')?.textContent === title)
    if (found === undefined) {
      throw new Error(`no conversation titled ${title}`)
    }
    return found
  })
  return item
}

/** The button that opens the conversation of `item`. */
function opener(item: HTMLElement): HTMLElement {
  return item.querySelector<HTMLElement>('button.open') as HTMLElement
}

/**
 * Whether `element` is inert. Svelte sets the `inert` property, which a
 * browser reflects as the attribute; jsdom only keeps the property.
 */
function isInert(element: Element | null): boolean {
  return (element as HTMLElement | null)?.inert === true
}

/** The texts of the conversation shown, once no reply is being written. */
function shownTexts(): string[] {
  return messages().map((item) => item.querySelector('.body')?.textContent?.trim() ?? '')
}

async function send(text: string) {
  await userEvent.type(screen.getByRole('textbox', { name: en.chat.message }), `${text}{Enter}`)
}

const exchange = (question: string, answer: string) => [
  storedMessage('user', question),
  storedMessage('assistant', answer),
]

describe('the list of conversations', () => {
  it('lists the conversations of earlier runs under the day they last changed', async () => {
    backend.addConversation({ title: 'Gifts', updatedAt: new Date(2020, 0, 1).getTime() })
    backend.addConversation({ title: 'Crêpes' })

    renderApp()

    await row('Crêpes')
    expect(within(sidebar()).getAllByRole('heading').map((h) => h.textContent)).toEqual([
      en.conversations.today,
      en.conversations.earlier,
    ])
    expect(
      within(within(sidebar()).getByRole('list', { name: en.conversations.earlier })).getByText(
        'Gifts',
      ),
    ).toBeDefined()
  })

  it('shows a conversation as soon as it starts, with its reply being written', async () => {
    renderApp()
    await loadModel()

    await send('How do I make crêpes?')

    const item = await row('How do I make crêpes?')
    expect(within(item).getByText(en.conversations.generating)).toBeDefined()
    expect(opener(item).getAttribute('aria-current')).toBe('page')

    backend.finishReply()
    await waitFor(() => expect(within(item).queryByText(en.conversations.generating)).toBeNull())
  })

  it('starts a new conversation with the button, or with Ctrl+N', async () => {
    renderApp()
    await loadModel()
    await send('Bonjour')
    backend.finishReply()
    await row('Bonjour')

    await userEvent.click(within(sidebar()).getByRole('button', { name: en.conversations.new }))
    expect(await screen.findByText(en.model.ready)).toBeDefined()
    expect(screen.queryByRole('log')).toBeNull()

    await userEvent.click(opener(await row('Bonjour')))
    expect(await screen.findByRole('log')).toBeDefined()

    await userEvent.keyboard('{Control>}n{/Control}')
    expect(await screen.findByText(en.model.ready)).toBeDefined()
    expect(document.activeElement).toBe(screen.getByRole('textbox', { name: en.chat.message }))
    expect(backend.created).toBe(1)
  })

  it('keeps a reply streaming while another conversation is shown, and shows the queue', async () => {
    renderApp()
    await loadModel()
    await send('Bonjour')
    backend.emit('Bon')

    await userEvent.keyboard('{Control>}n{/Control}')
    await send('Salut')

    const waiting = await row('Salut')
    expect(within(waiting).getByText(en.conversations.queued)).toBeDefined()
    expect(screen.getByRole('status').textContent).toContain(en.chat.waiting)
    expect(within(await row('Bonjour')).getByText(en.conversations.generating)).toBeDefined()

    backend.emit('jour !')
    await userEvent.click(opener(await row('Bonjour')))

    await waitFor(() => expect(messages()).toHaveLength(2))
    expect(messages()[1].textContent).toContain('Bonjour !')
    expect(screen.getByRole('button', { name: en.chat.stop })).toBeDefined()
    backend.finishReply()
    await waitFor(() => expect(within(waiting).getByText(en.conversations.generating)).toBeDefined())
  })

  it('renames a conversation in place', async () => {
    backend.addConversation({ title: 'Crêpes' })
    renderApp()

    await userEvent.click(
      within(await row('Crêpes')).getByRole('button', { name: en.conversations.rename('Crêpes') }),
    )
    const field = screen.getByRole('textbox', { name: en.conversations.titleField })
    await userEvent.clear(field)
    await userEvent.type(field, 'Pancakes{Enter}')

    expect(await row('Pancakes')).toBeDefined()
    expect(backend.conversations[0].title).toBe('Pancakes')
  })

  it('deletes a conversation only once the user confirms', async () => {
    const id = backend.addConversation({ title: 'Crêpes', messages: exchange('Crêpes?', 'Flour.') })
    localStorage.setItem(LAST_CONVERSATION_KEY, id)
    renderApp()
    const deleteButton = within(await row('Crêpes')).getByRole('button', {
      name: en.conversations.delete('Crêpes'),
    })

    await userEvent.click(deleteButton)
    const dialog = screen.getByRole('alertdialog', { name: en.conversations.deleteQuestion })
    expect(dialog.textContent).toContain(en.conversations.deleteForGood('Crêpes'))
    expect(dialog.textContent).not.toContain(en.conversations.deleteStopsReply)
    expect(isInert(screen.getByRole('banner').closest('.app'))).toBe(true)

    await userEvent.click(within(dialog).getByRole('button', { name: en.conversations.cancel }))
    expect(screen.queryByRole('alertdialog')).toBeNull()
    expect(backend.deletions).toEqual([])
    expect(isInert(screen.getByRole('banner').closest('.app'))).toBe(false)

    await userEvent.click(deleteButton)
    await userEvent.click(screen.getByRole('button', { name: en.conversations.confirmDelete }))

    expect(backend.deletions).toEqual([id])
    await waitFor(() => expect(within(sidebar()).queryByText('Crêpes')).toBeNull())
    expect(screen.queryByRole('log')).toBeNull()
  })

  it('warns that deleting a conversation stops its reply in progress', async () => {
    renderApp()
    await loadModel()
    await send('Bonjour')

    await userEvent.click(
      within(await row('Bonjour')).getByRole('button', { name: en.conversations.delete('Bonjour') }),
    )

    expect(screen.getByRole('alertdialog').textContent).toContain(
      en.conversations.deleteStopsReply,
    )
  })
})

describe('restarting', () => {
  it('reopens the conversation open when the app last closed', async () => {
    const id = backend.addConversation({ title: 'Crêpes', messages: exchange('Crêpes?', 'Flour.') })
    backend.addConversation({ title: 'Newer' })
    localStorage.setItem(LAST_CONVERSATION_KEY, id)

    renderApp()

    await waitFor(() => expect(shownTexts()).toEqual(['Crêpes?', 'Flour.']))
    expect(opener(await row('Crêpes')).getAttribute('aria-current')).toBe('page')
    // No model is loaded at start: the conversation can be read, not continued.
    expect(screen.getByRole('textbox', { name: en.chat.message })).toHaveProperty('disabled', true)
  })

  it('finds the conversations again, and the one that was open', async () => {
    const first = renderApp()
    await loadModel()
    await send('Bonjour')
    backend.emit('Salut !')
    backend.finishReply()
    await waitFor(() => expect(shownTexts()).toEqual(['Bonjour', 'Salut !']))
    first.unmount()

    renderApp()

    expect(await row('Bonjour')).toBeDefined()
    await waitFor(() => expect(shownTexts()).toEqual(['Bonjour', 'Salut !']))
  })
})

describe('the sidebar', () => {
  it('folds away and back with the button of the top bar', async () => {
    renderApp()
    const toggle = screen.getByRole('button', { name: en.conversations.list })
    expect(toggle.getAttribute('aria-expanded')).toBe('true')

    await userEvent.click(toggle)
    expect(screen.queryByRole('navigation')).toBeNull()
    expect(toggle.getAttribute('aria-expanded')).toBe('false')

    await userEvent.click(toggle)
    expect(sidebar()).toBeDefined()
  })

  describe('on a narrow window', () => {
    beforeEach(() => {
      setNarrowWindow(true)
    })

    it('is hidden at first, and opens over the conversation with the focus in it', async () => {
      renderApp()
      expect(screen.queryByRole('navigation')).toBeNull()

      await userEvent.click(screen.getByRole('button', { name: en.conversations.list }))

      expect(document.activeElement).toBe(
        within(sidebar()).getByRole('button', { name: en.conversations.new }),
      )
      expect(isInert(screen.getByRole('main').closest('.chat'))).toBe(true)
    })

    it('closes once a conversation is chosen', async () => {
      backend.addConversation({ title: 'Crêpes', messages: exchange('Crêpes?', 'Flour.') })
      renderApp()
      await userEvent.click(screen.getByRole('button', { name: en.conversations.list }))

      await userEvent.click(opener(await row('Crêpes')))

      expect(screen.queryByRole('navigation')).toBeNull()
      await waitFor(() => expect(shownTexts()).toEqual(['Crêpes?', 'Flour.']))
    })

    it('closes with Escape', async () => {
      renderApp()
      await userEvent.click(screen.getByRole('button', { name: en.conversations.list }))

      await userEvent.keyboard('{Escape}')

      expect(screen.queryByRole('navigation')).toBeNull()
    })
  })
})

describe('when the conversations cannot be opened', () => {
  const path = '/home/user/.local/share/org.libria.desktop/libria.db'

  it('says so in place of the chat, with the file to look at and what to do', async () => {
    backend.startupProblemAnswer = { problem: 'database', path }
    renderApp()

    expect(await screen.findByRole('heading', { name: en.startup.title })).toBeDefined()
    expect(screen.getByText(path)).toBeDefined()
    expect(screen.getByText(en.startup.problems.database.what)).toBeDefined()
    expect(screen.getByText(en.startup.problems.database.remedy)).toBeDefined()
    expect(screen.queryByRole('textbox')).toBeNull()
    expect(screen.queryByRole('button', { name: en.model.choose })).toBeNull()
  })

  it('names the folder that could not be made', async () => {
    backend.startupProblemAnswer = { problem: 'data_folder', path: '/home/user/.local/share' }
    renderApp()

    expect(await screen.findByText(en.startup.problems.data_folder.what)).toBeDefined()
    expect(screen.getByText('/home/user/.local/share')).toBeDefined()
  })

  it('can be read in French', async () => {
    backend.startupProblemAnswer = { problem: 'database', path }
    renderApp()
    await screen.findByRole('heading', { name: en.startup.title })

    await userEvent.click(screen.getByRole('button', { name: 'Français' }))

    expect(screen.getByRole('heading', { name: fr.startup.title })).toBeDefined()
  })
})
