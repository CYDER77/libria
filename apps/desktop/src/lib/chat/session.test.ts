import { beforeEach, describe, expect, it, vi } from 'vitest'

import { USUAL_THINKING, type MessageView } from '../api'
import { readStored } from '../storage'
import {
  CONVERSATION_ID,
  FakeBackend,
  importedModel,
  NO_THINKING,
  storedMessage,
} from '../testing/fake-backend'
import { ChatSession, LAST_CONVERSATION_KEY } from './session.svelte'

/** Lets pending promise callbacks run. */
const flush = () => new Promise((resolve) => setTimeout(resolve, 0))

let backend: FakeBackend
let session: ChatSession

beforeEach(() => {
  backend = new FakeBackend()
  session = new ChatSession(backend)
})

/** A model of the library, imported from the user's files. */
const MODEL = importedModel('/home/user/models/qwen2.5-0.5b-instruct-q4_k_m.gguf')
const OTHER_MODEL = importedModel('/home/user/models/llama-3.2-1b-instruct-q4_k_m.gguf')

async function loadAModel() {
  const loading = session.useModel(MODEL)
  await flush()
  backend.finishLoading()
  await loading
}

/** What the session says of the first model once it is loaded: it cannot be asked not to think. */
const READY = {
  status: 'ready',
  file: MODEL.name,
  path: MODEL.path,
  thinking: NO_THINKING,
  settings: null,
}

/**
 * Sends `text` and waits until the backend has it, so that the test can
 * stream the reply; returns the send, which ends with the reply.
 */
async function startSending(text: string): Promise<{ sending: Promise<void> }> {
  const sending = session.send(text)
  await flush()
  return { sending }
}

describe('using a model', () => {
  it('knows what the model loaded runs with', async () => {
    backend.modelSettings = {
      contextTokens: 16_384,
      trainedTokens: 262_144,
      replyTokens: 8_192,
      sampling: [{ setting: 'temperature', value: 0.7, source: 'model' }],
    }

    await loadAModel()

    expect(session.model).toEqual({ ...READY, settings: backend.modelSettings })
  })

  it('starts with no model, no message and no error', () => {
    expect(session.model).toEqual({ status: 'none' })
    expect(session.messages).toEqual([])
    expect(session.error).toBeNull()
  })

  it('loads the model of the library, without importing it again', async () => {
    const loading = session.useModel(MODEL)
    await flush()

    expect(backend.imports).toEqual([])
    expect(backend.loads).toEqual([MODEL.path])

    backend.finishLoading()
    await loading
  })

  it('shows the file name while loading, then the model as ready', async () => {
    const loading = session.useModel(MODEL)
    await flush()

    expect(session.model).toEqual({ status: 'loading', file: MODEL.name, path: MODEL.path })

    backend.finishLoading()
    await loading

    expect(session.model).toEqual(READY)
  })

  it('keeps the model loaded before when the worker refused the new one before loading it', async () => {
    await loadAModel()

    const loading = session.useModel(OTHER_MODEL)
    await flush()
    backend.failLoading('not_enough_memory', {
      neededBytes: 9_000,
      availableBytes: 4_000,
      modelKept: true,
    })
    await loading

    expect(session.model).toEqual(READY)
    expect(session.canSend).toBe(true)
    expect(session.failure).toMatchObject({
      code: 'not_enough_memory',
      neededBytes: 9_000,
      availableBytes: 4_000,
    })
  })

  it('has no model any more when the load failed after the one before was freed', async () => {
    await loadAModel()

    const loading = session.useModel(OTHER_MODEL)
    await flush()
    backend.failLoading('engine_failure', { details: 'invalid vector subscript' })
    await loading

    expect(session.model).toEqual({ status: 'none' })
    expect(session.failure?.details).toBe('invalid vector subscript')
  })

  it('reports a failed load and leaves no model', async () => {
    const loading = session.useModel(MODEL)
    await flush()
    backend.failLoading('unsupported_format')
    await loading

    expect(session.model).toEqual({ status: 'none' })
    expect(session.error).toBe('unsupported_format')
  })

  it('cannot choose another model while one is loading or a reply is being written', async () => {
    expect(session.canChooseModel).toBe(true)

    const loading = session.useModel(MODEL)
    await flush()
    expect(session.canChooseModel).toBe(false)

    backend.finishLoading()
    await loading
    void session.send('Bonjour')
    expect(session.canChooseModel).toBe(false)
  })

  it('ignores a second choice while a model is loading', async () => {
    void session.useModel(MODEL)
    await flush()

    void session.useModel(OTHER_MODEL)
    await flush()

    expect(backend.loads).toEqual([MODEL.path])
  })

  it('ignores a new choice while a reply is being written, keeping the model', async () => {
    await loadAModel()
    void session.send('Bonjour')

    void session.useModel(OTHER_MODEL)
    await flush()

    expect(backend.loads).toEqual([MODEL.path])
    expect(session.model).toEqual(READY)
  })

  it('reports an unexpected failure as internal', async () => {
    vi.spyOn(console, 'error').mockImplementation(() => {})
    backend.loadModel = () => Promise.reject(new Error('IPC down'))

    await session.useModel(MODEL)

    expect(session.error).toBe('internal')
  })
})

describe('sending before any model is ready', () => {
  it('sends nothing, starts no conversation and shows nothing', async () => {
    void session.send('Bonjour')
    await flush()

    expect(backend.sent).toEqual([])
    expect(backend.created).toBe(0)
    expect(session.messages).toEqual([])
  })
})

describe('sending a message', () => {
  beforeEach(loadAModel)

  it('can send only once a model is ready and no reply is asked for in the conversation', async () => {
    expect(session.canSend).toBe(true)

    void session.send('Bonjour')

    expect(session.canSend).toBe(false)
  })

  it('sends nothing while a reply is being written', async () => {
    void session.send('Bonjour')

    void session.send('Encore')
    await flush()

    expect(backend.sent).toEqual([{ conversationId: CONVERSATION_ID, text: 'Bonjour' }])
    expect(session.messages).toHaveLength(2)
  })

  it('starts a conversation with the first message, then sends every message to it', async () => {
    const first = await startSending('Bonjour')
    backend.finishReply()
    await first.sending
    const second = await startSending('Encore')
    backend.finishReply()
    await second.sending

    expect(backend.created).toBe(1)
    expect(backend.sent).toEqual([
      { conversationId: CONVERSATION_ID, text: 'Bonjour' },
      { conversationId: CONVERSATION_ID, text: 'Encore' },
    ])
  })

  it('reports a conversation that cannot be started, and keeps nothing', async () => {
    backend.createConversation = () => Promise.reject('storage_failure')

    await session.send('Bonjour')

    expect(session.error).toBe('storage_failure')
    expect(session.replying).toBe(false)
    expect(session.messages).toEqual([])
    expect(backend.sent).toEqual([])
  })

  it('shows the message and an empty reply being written', () => {
    void session.send('Bonjour')

    expect(session.replying).toBe(true)
    expect(session.messages).toEqual([
      { ...storedMessage('user', 'Bonjour'), streaming: false, thinkingSince: null, answerAsked: false },
      { ...storedMessage('assistant', ''), streaming: true, thinkingSince: null, answerAsked: false },
    ])
  })

  it('streams each chunk into the last message', async () => {
    await startSending('Bonjour')

    backend.emit('Bon')
    backend.emit('jour !')

    expect(session.messages.at(-1)?.text).toBe('Bonjour !')
    expect(session.messages).toHaveLength(2)
  })

  it('replaces the streamed text with the conversation kept by the worker', async () => {
    const { sending } = await startSending('Bonjour')
    backend.emit('Salut')
    // The worker holds more than the screen received: its version wins.
    backend.finishReply({ kept: 'Salut !' })
    await sending

    expect(session.replying).toBe(false)
    expect(session.messages).toEqual([
      { ...storedMessage('user', 'Bonjour'), streaming: false, thinkingSince: null, answerAsked: false },
      { ...storedMessage('assistant', 'Salut !'), streaming: false, thinkingSince: null, answerAsked: false },
    ])
  })

  it('ignores a chunk that arrives after the reply has ended', async () => {
    const { sending } = await startSending('Bonjour')
    backend.emit('Salut')
    backend.finishReply()
    await sending

    backend.lastOnChunk?.({ part: 'answer', text: ' encore' })

    expect(session.messages.at(-1)?.text).toBe('Salut')
  })

  it('reports a failed reply and keeps what the worker kept', async () => {
    const { sending } = await startSending('Bonjour')
    backend.emit('Sal')
    backend.failReply('context_too_long')
    await sending

    expect(session.error).toBe('context_too_long')
    expect(session.replying).toBe(false)
    expect(session.messages.at(-1)).toEqual({
      ...storedMessage('assistant', 'Sal', { interruption: { kind: 'stopped' } }),
      streaming: false,
      thinkingSince: null,
      answerAsked: false,
    })
  })

  it('clears the previous error when a new message is sent', async () => {
    const first = await startSending('Bonjour')
    backend.failReply('empty_reply')
    await first.sending

    void session.send('Encore')

    expect(session.error).toBeNull()
  })
})

describe('stopping a reply', () => {
  beforeEach(loadAModel)

  it('asks the worker to stop the conversation’s reply and keeps it as interrupted', async () => {
    const { sending } = await startSending('Raconte une histoire')
    backend.emit('Il était une fois')

    await session.stop()
    expect(backend.stops).toEqual([CONVERSATION_ID])
    // The reply goes on until the worker has actually stopped.
    expect(session.replying).toBe(true)

    backend.finishReply({ interruption: { kind: 'stopped' } })
    await sending

    expect(session.replying).toBe(false)
    expect(session.messages.at(-1)).toMatchObject({
      text: 'Il était une fois',
      interruption: { kind: 'stopped' },
    })
  })
})

describe('a model that thinks', () => {
  /** The time the session reads, in milliseconds. */
  let time: number

  beforeEach(async () => {
    time = 5_000
    session = new ChatSession(backend, () => time)
    backend.thinkingControls = { ...NO_THINKING, canBeTurnedOff: true, canBeEnded: true }
    await loadAModel()
  })

  it('has its reasoning kept apart from its answer, and timed until it answers', async () => {
    const { sending } = await startSending('17 × 23 ?')
    expect(session.messages.at(-1)).toMatchObject({ reasoning: null, thinkingSince: null, answerAsked: false })

    backend.emit('17 × 20', { part: 'reasoning' })
    time = 9_000
    backend.emit(' = 340.', { part: 'reasoning' })
    expect(session.messages.at(-1)).toMatchObject({
      reasoning: '17 × 20 = 340.',
      text: '',
      thinkingSince: 5_000,
    })

    backend.emit('391')
    expect(session.messages.at(-1)).toMatchObject({ text: '391', thinkingSince: null, answerAsked: false })

    backend.finishReply()
    await sending
    expect(session.messages.at(-1)).toMatchObject({ reasoning: '17 × 20 = 340.', text: '391' })
  })

  it('is no longer thinking once its reply failed and cannot be read again', async () => {
    backend.openConversation = () => Promise.reject('engine_stopped')
    const { sending } = await startSending('17 × 23 ?')
    backend.emit('17 × 20', { part: 'reasoning' })
    backend.failReply('engine_stopped')
    await sending

    expect(session.messages.at(-1)).toMatchObject({ streaming: false, thinkingSince: null, answerAsked: false })
  })

  it('can be asked for its answer while it thinks, when it obeys', async () => {
    expect(session.canEndReasoning).toBe(false)
    const { sending } = await startSending('17 × 23 ?')
    expect(session.canEndReasoning).toBe(false)

    backend.emit('17 × 20', { part: 'reasoning' })
    expect(session.canEndReasoning).toBe(true)
    await session.endReasoning()
    expect(backend.endedReasonings).toEqual([CONVERSATION_ID])

    backend.emit('391')
    expect(session.canEndReasoning).toBe(false)
    backend.finishReply()
    await sending
  })

  it('cannot be asked for its answer when it would not obey', async () => {
    backend.thinkingControls = { ...NO_THINKING, canBeTurnedOff: true, canBeEnded: false }
    await loadAModel()
    await startSending('17 × 23 ?')

    backend.emit('17 × 20', { part: 'reasoning' })

    expect(session.canEndReasoning).toBe(false)
  })

  it('shows at once that its answer was asked for, and asks only once', async () => {
    const { sending } = await startSending('17 × 23 ?')
    backend.emit('17 × 20', { part: 'reasoning' })
    expect(session.messages.at(-1)).toMatchObject({ answerAsked: false })

    // The model still has to close its reasoning, which takes seconds.
    void session.endReasoning()
    expect(session.messages.at(-1)).toMatchObject({ answerAsked: true })
    await session.endReasoning()
    expect(backend.endedReasonings).toEqual([CONVERSATION_ID])

    backend.emit('391')
    backend.finishReply()
    await sending
    expect(session.messages.at(-1)).toMatchObject({ text: '391', answerAsked: false })
  })

  it('reports an answer that could not be asked for, which can be asked again', async () => {
    backend.endReasoning = () => Promise.reject('engine_stopped')
    await startSending('17 × 23 ?')
    backend.emit('17 × 20', { part: 'reasoning' })

    await session.endReasoning()

    expect(session.error).toBe('engine_stopped')
    expect(session.messages.at(-1)).toMatchObject({ answerAsked: false })
  })
})

describe('choosing how the model thinks', () => {
  const AT_ONCE = { ...USUAL_THINKING, enabled: false }

  beforeEach(async () => {
    backend.thinkingControls = { ...NO_THINKING, canBeTurnedOff: true, canBeEnded: true }
    await loadAModel()
  })

  it('is offered as the model loaded allows', async () => {
    expect(session.thinkingControls?.canBeTurnedOff).toBe(true)

    session = new ChatSession(backend)

    expect(session.thinkingControls).toBeNull()
  })

  it('advises to think, or harder, when the model could, against an empty reply', async () => {
    expect(session.thinkingAdvice).toBeNull()
    await session.setThinking(AT_ONCE)
    expect(session.thinkingAdvice).toBe('think')

    backend.thinkingControls = { ...NO_THINKING, efforts: ['low', 'medium'] }
    await loadAModel()
    expect(session.thinkingAdvice).toBe('harder')

    // A harder one than the model knows is its hardest.
    await session.setThinking({ ...USUAL_THINKING, effort: 'high' })
    expect(session.thinkingAdvice).toBeNull()
  })

  it('is remembered for a conversation not started yet, and starts it that way', async () => {
    await session.setThinking(AT_ONCE)
    expect(session.thinking).toEqual(AT_ONCE)
    expect(backend.created).toBe(0)

    const { sending } = await startSending('Bonjour')
    backend.finishReply()
    await sending

    expect(backend.conversation().thinking).toEqual(AT_ONCE)
    expect(session.thinking).toEqual(AT_ONCE)
  })

  it('belongs to each conversation', async () => {
    const quick = backend.addConversation({ thinking: AT_ONCE })
    const slow = backend.addConversation()

    await session.openConversation(quick)
    expect(session.thinking).toEqual(AT_ONCE)
    await session.openConversation(slow)
    expect(session.thinking).toEqual(USUAL_THINKING)

    await session.setThinking(AT_ONCE)
    expect(backend.conversation(slow).thinking).toEqual(AT_ONCE)
    session.newConversation()
    expect(session.thinking).toEqual(USUAL_THINKING)
  })

  it('is kept when it changes while the conversation is being started', async () => {
    const sending = session.send('Bonjour')
    await session.setThinking(AT_ONCE)
    await flush()
    backend.finishReply()
    await sending

    expect(backend.conversation().thinking).toEqual(AT_ONCE)
    expect(session.thinking).toEqual(AT_ONCE)
  })

  it('goes back to what the worker holds when the change is refused', async () => {
    const id = backend.addConversation()
    await session.openConversation(id)
    backend.thinkingFailure = 'storage_failure'

    await session.setThinking(AT_ONCE)

    expect(session.thinking).toEqual(USUAL_THINKING)
    expect(session.error).toBe('storage_failure')
  })
})

describe('a reply cut by a limit', () => {
  const cut = (more = {}) =>
    storedMessage('assistant', 'Il était', {
      interruption: { kind: 'max_tokens', tokens: 2_048 },
      ...more,
    })

  async function openCutReply(reply = cut()): Promise<string> {
    const id = backend.addConversation({ messages: [storedMessage('user', 'Raconte'), reply] })
    await session.openConversation(id)
    return id
  }

  it('goes on in the same message', async () => {
    await loadAModel()
    const id = await openCutReply()
    expect(session.canContinue).toBe(true)

    const continuing = session.continueReply()
    await flush()
    expect(backend.continued).toEqual([id])
    expect(session.replying).toBe(true)
    expect(session.canContinue).toBe(false)
    expect(session.messages.at(-1)).toMatchObject({ streaming: true, interruption: null })

    backend.emit(' une fois')
    expect(session.messages).toHaveLength(2)
    expect(session.messages.at(-1)?.text).toBe('Il était une fois')

    backend.finishReply()
    await continuing
    expect(session.replying).toBe(false)
    expect(session.messages.at(-1)).toMatchObject({
      text: 'Il était une fois',
      interruption: null,
      streaming: false,
    })
  })

  it('goes on with the reasoning it was cut in', async () => {
    await loadAModel()
    await openCutReply(cut({ text: '', reasoning: '17 ×' }))

    const continuing = session.continueReply()
    await flush()
    backend.emit(' 20', { part: 'reasoning' })

    expect(session.messages.at(-1)?.reasoning).toBe('17 × 20')
    backend.finishReply()
    await continuing
  })

  it('shows the cut reply again when it could not go on', async () => {
    await loadAModel()
    await openCutReply()
    backend.continueReply = () => Promise.reject('context_too_long')

    await session.continueReply()

    expect(session.error).toBe('context_too_long')
    expect(session.messages.at(-1)).toMatchObject({ text: 'Il était', streaming: false })
    expect(session.canContinue).toBe(true)
  })

  it('cannot go on without a model', async () => {
    const id = await openCutReply()

    expect(session.canContinue).toBe(false)
    await session.continueReply()

    expect(backend.continued).toEqual([])
    expect(backend.conversation(id).state).toBe('idle')
  })

  it.each([{ kind: 'stopped' as const }, { kind: 'full_context' as const, tokens: 4_096 }, null])(
    'is the only one that can go on: not one ended by %o',
    async (interruption) => {
      await loadAModel()
      await openCutReply(cut({ interruption }))

      expect(session.canContinue).toBe(false)
    },
  )
})

describe('a message without an answer', () => {
  const question = storedMessage('user', 'Bonjour')
  const onlyThought = storedMessage('assistant', '', {
    reasoning: 'Hmm',
    interruption: { kind: 'stopped' },
  })

  async function open(...messages: MessageView[]): Promise<string> {
    const id = backend.addConversation({ messages })
    await session.openConversation(id)
    return id
  }

  it('can be tried again after an empty reply, without being sent twice', async () => {
    await loadAModel()
    const { sending } = await startSending('Bonjour')
    expect(session.unanswered).toBe(false)
    backend.failReply('empty_reply')
    await sending
    expect(session.unanswered).toBe(true)
    expect(session.canRetry).toBe(true)

    const retrying = session.retryReply()
    await flush()
    expect(backend.retried).toEqual([CONVERSATION_ID])
    expect(session.error).toBeNull()
    expect(session.unanswered).toBe(false)
    expect(session.messages.at(-1)).toMatchObject({ role: 'assistant', streaming: true })

    backend.emit('Salut')
    backend.finishReply()
    await retrying
    expect(session.messages.map(({ text }) => text)).toEqual(['Bonjour', 'Salut'])
    expect(session.unanswered).toBe(false)
    expect(backend.sent).toHaveLength(1)
  })

  it('gets its new reply in place of a reasoning without an answer', async () => {
    await loadAModel()
    await open(question, onlyThought)

    const retrying = session.retryReply()
    await flush()

    expect(session.messages).toHaveLength(2)
    expect(session.messages.at(-1)).toMatchObject({ reasoning: null, streaming: true })
    backend.emit('Salut')
    backend.finishReply()
    await retrying
    expect(session.messages.map(({ text }) => text)).toEqual(['Bonjour', 'Salut'])
  })

  it('stays as it was when the model writes nothing again', async () => {
    await loadAModel()
    await open(question, onlyThought)

    const retrying = session.retryReply()
    await flush()
    backend.failReply('empty_reply')
    await retrying

    expect(session.error).toBe('empty_reply')
    expect(session.messages.at(-1)).toMatchObject({ reasoning: 'Hmm', streaming: false })
    expect(session.canRetry).toBe(true)
  })

  it('is known as such without a model, which cannot try again', async () => {
    await open(question)

    expect(session.unanswered).toBe(true)
    expect(session.canRetry).toBe(false)
    await session.retryReply()

    expect(backend.retried).toEqual([])
  })

  it.each([
    ['an answer', storedMessage('assistant', 'Salut')],
    [
      'the start of one',
      storedMessage('assistant', 'Sal', { interruption: { kind: 'stopped' } }),
    ],
    [
      'a reasoning that can go on',
      { ...onlyThought, interruption: { kind: 'max_tokens' as const, tokens: 2_048 } },
    ],
    [
      'a reasoning that filled the context window',
      { ...onlyThought, interruption: { kind: 'full_context' as const, tokens: 4_096 } },
    ],
  ])('is not one that got %s', async (_, reply) => {
    await loadAModel()
    await open(question, reply)

    expect(session.unanswered).toBe(false)
    expect(session.canRetry).toBe(false)
  })

  it('is not one whose reply is on its way, nor is an empty conversation', async () => {
    await loadAModel()
    expect(session.unanswered).toBe(false)

    const id = backend.addConversation({ messages: [question] })
    backend.changeState(id, 'generating')
    await session.start()
    await session.openConversation(id)

    expect(session.unanswered).toBe(false)
  })
})

describe('when the worker cannot answer', () => {
  beforeEach(loadAModel)

  it('reports a conversation it cannot reload and ends the reply shown so far', async () => {
    backend.openConversation = () => Promise.reject('engine_stopped')
    const { sending } = await startSending('Bonjour')
    backend.emit('Sal')
    backend.finishReply()
    await sending

    expect(session.error).toBe('engine_stopped')
    expect(session.replying).toBe(false)
    expect(session.messages.at(-1)).toEqual({
      ...storedMessage('assistant', 'Sal'),
      streaming: false,
      thinkingSince: null,
      answerAsked: false,
    })
  })

  it('keeps the reply’s own failure rather than the reload’s', async () => {
    backend.openConversation = () => Promise.reject('engine_stopped')
    const { sending } = await startSending('Bonjour')
    backend.failReply('context_too_long')
    await sending

    expect(session.error).toBe('context_too_long')
  })

  it('reports a stop request that failed', async () => {
    backend.stopGeneration = () => Promise.reject('engine_stopped')
    await startSending('Raconte une histoire')

    await session.stop()

    expect(session.error).toBe('engine_stopped')
  })
})

describe('the error banner', () => {
  it('can be dismissed', async () => {
    const loading = session.useModel(MODEL)
    await flush()
    backend.failLoading('model_not_found')
    await loading

    session.dismissError()

    expect(session.error).toBeNull()
  })
})

/** A question of the user and the model's answer, as stored. */
function exchange(question: string, answer: string) {
  return [storedMessage('user', question), storedMessage('assistant', answer)]
}

/** The ids of the conversations listed, in order. */
function listed(): string[] {
  return session.conversations.map(({ id }) => id)
}

/** The texts of the conversation shown. */
function shownTexts(): string[] {
  return session.messages.map(({ text }) => text)
}

/** The state of the conversation `id`, as the list shows it. */
function stateOf(id: string) {
  return session.conversations.find((conversation) => conversation.id === id)?.state
}

describe('when the conversations cannot be opened', () => {
  const problem = {
    problem: 'database',
    path: '/home/user/.local/share/org.libria.desktop/libria.db',
  } as const

  it('says why, and asks the worker nothing more', async () => {
    backend.startupProblemAnswer = problem
    backend.addConversation({ title: 'Out of reach' })

    await session.start()

    expect(session.startupProblem).toEqual(problem)
    expect(session.conversations).toEqual([])
    expect(backend.listeners).toBe(0)
  })

  it('starts as usual when there is no problem', async () => {
    const stored = backend.addConversation({ title: 'Kept' })

    await session.start()

    expect(session.startupProblem).toBeNull()
    expect(listed()).toEqual([stored])
  })

  it('starts as usual, reporting the failure, when the question itself fails', async () => {
    vi.spyOn(console, 'error').mockImplementation(() => {})
    backend.startupProblem = () => Promise.reject(new Error('IPC failure'))
    const stored = backend.addConversation({ title: 'Kept' })

    await session.start()

    expect(session.startupProblem).toBeNull()
    expect(session.error).toBe('internal')
    expect(listed()).toEqual([stored])
  })
})

describe('the list of conversations', () => {
  it('lists the stored conversations at start, as the worker orders them', async () => {
    const older = backend.addConversation({ title: 'Older', updatedAt: 1_000 })
    const newer = backend.addConversation({ title: 'Newer', updatedAt: 2_000 })

    await session.start()

    expect(listed()).toEqual([newer, older])
    expect(session.conversations[0]).toEqual({
      id: newer,
      title: 'Newer',
      updatedAt: 2_000,
      state: 'idle',
    })
  })

  it('starts on a new conversation, with nothing saved, when none was open before', async () => {
    backend.addConversation({ title: 'Older' })

    await session.start()

    expect(session.openId).toBeNull()
    expect(session.messages).toEqual([])
    expect(backend.created).toBe(0)
  })

  it('reports a list that cannot be read', async () => {
    backend.listConversations = () => Promise.reject('storage_failure')

    await session.start()

    expect(session.error).toBe('storage_failure')
    expect(session.conversations).toEqual([])
  })

  it('shows a new conversation as soon as its first message is sent, with its title', async () => {
    await session.start()
    await loadAModel()

    await startSending('How do I make crêpes?')

    expect(listed()).toEqual([CONVERSATION_ID])
    expect(session.conversations[0]).toMatchObject({
      title: 'How do I make crêpes?',
      state: 'generating',
    })
  })

  it('follows each conversation’s state as the worker reports it', async () => {
    const id = backend.addConversation({ title: 'Trip' })
    await session.start()

    backend.changeState(id, 'queued')
    expect(stateOf(id)).toBe('queued')

    backend.changeState(id, 'generating')
    expect(stateOf(id)).toBe('generating')

    backend.changeState(id, 'idle')
    expect(stateOf(id)).toBe('idle')
  })

  it('puts the conversation written in last at the top once its reply has ended', async () => {
    const older = backend.addConversation({ title: 'Older', updatedAt: 1_000 })
    const newer = backend.addConversation({ title: 'Newer', updatedAt: 2_000 })
    await session.start()
    await loadAModel()
    await session.openConversation(older)

    const { sending } = await startSending('Again')
    backend.finishReply()
    await sending

    expect(listed()).toEqual([older, newer])
  })

  it('stops listening to the worker once disposed', async () => {
    await session.start()
    expect(backend.listeners).toBe(1)

    session.dispose()

    expect(backend.listeners).toBe(0)
  })
})

describe('opening a conversation', () => {
  beforeEach(loadAModel)

  it('shows the messages it holds', async () => {
    const id = backend.addConversation({ title: 'Crêpes', messages: exchange('Crêpes?', 'Flour.') })
    await session.start()

    await session.openConversation(id)

    expect(session.openId).toBe(id)
    expect(shownTexts()).toEqual(['Crêpes?', 'Flour.'])
    expect(session.canSend).toBe(true)
  })

  it('remembers it for the next start', async () => {
    const id = backend.addConversation({ title: 'Crêpes' })
    await session.start()

    await session.openConversation(id)

    expect(readStored(LAST_CONVERSATION_KEY)).toBe(id)
  })

  it('sends the next message to it', async () => {
    const id = backend.addConversation({ title: 'Crêpes', messages: exchange('Crêpes?', 'Flour.') })
    await session.start()
    await session.openConversation(id)

    await startSending('And eggs?')

    expect(backend.sent).toEqual([{ conversationId: id, text: 'And eggs?' }])
    expect(backend.created).toBe(0)
    expect(shownTexts()).toEqual(['Crêpes?', 'Flour.', 'And eggs?', ''])
  })

  it('cannot send until the conversation has been read', async () => {
    const id = backend.addConversation({ title: 'Crêpes', messages: exchange('Crêpes?', 'Flour.') })
    await session.start()
    const read = backend.openConversation.bind(backend)
    let answer = () => {}
    backend.openConversation = (conversationId) =>
      new Promise((resolve) => {
        answer = () => resolve(read(conversationId))
      })

    const opening = session.openConversation(id)
    expect(session.canSend).toBe(false)
    void session.send('Eggs?')

    answer()
    await opening
    expect(backend.sent).toEqual([])
    expect(shownTexts()).toEqual(['Crêpes?', 'Flour.'])
    expect(session.canSend).toBe(true)
  })

  it('reports a conversation that cannot be opened', async () => {
    await session.start()

    await session.openConversation('gone')

    expect(session.error).toBe('conversation_not_found')
    expect(session.messages).toEqual([])
  })
})

describe('starting a new conversation', () => {
  beforeEach(loadAModel)

  it('shows an empty conversation, saves nothing and forgets the one open', async () => {
    const id = backend.addConversation({ title: 'Crêpes', messages: exchange('Crêpes?', 'Flour.') })
    await session.start()
    await session.openConversation(id)

    session.newConversation()

    expect(session.openId).toBeNull()
    expect(session.messages).toEqual([])
    expect(backend.created).toBe(0)
    expect(readStored(LAST_CONVERSATION_KEY)).toBeNull()
  })

  it('gives the first message a conversation of its own, remembered for the next start', async () => {
    const id = backend.addConversation({ title: 'Crêpes' })
    await session.start()
    await session.openConversation(id)
    session.newConversation()

    await startSending('Hello')

    expect(backend.sent).toEqual([{ conversationId: CONVERSATION_ID, text: 'Hello' }])
    expect(session.openId).toBe(CONVERSATION_ID)
    expect(readStored(LAST_CONVERSATION_KEY)).toBe(CONVERSATION_ID)
  })
})

describe('restoring at start', () => {
  it('reopens the conversation open when the app last closed', async () => {
    const id = backend.addConversation({ title: 'Crêpes', messages: exchange('Crêpes?', 'Flour.') })
    backend.addConversation({ title: 'Newer' })
    localStorage.setItem(LAST_CONVERSATION_KEY, id)

    await session.start()

    expect(session.openId).toBe(id)
    expect(shownTexts()).toEqual(['Crêpes?', 'Flour.'])
  })

  it('starts on a new conversation when the last one open has been deleted since', async () => {
    backend.addConversation({ title: 'Crêpes' })
    localStorage.setItem(LAST_CONVERSATION_KEY, 'deleted-since')

    await session.start()

    expect(session.openId).toBeNull()
    expect(session.error).toBeNull()
  })

  it('finds the conversations of the previous run after a restart', async () => {
    await session.start()
    await loadAModel()
    const { sending } = await startSending('Bonjour')
    backend.emit('Salut !')
    backend.finishReply()
    await sending
    session.dispose()

    const restarted = new ChatSession(backend)
    await restarted.start()

    expect(restarted.conversations.map(({ id }) => id)).toEqual([CONVERSATION_ID])
    expect(restarted.openId).toBe(CONVERSATION_ID)
    expect(restarted.messages.map(({ text }) => text)).toEqual(['Bonjour', 'Salut !'])
  })
})

describe('a reply in a conversation not on screen', () => {
  beforeEach(async () => {
    await session.start()
    await loadAModel()
  })

  it('keeps streaming into its own conversation while another one is shown', async () => {
    const { sending } = await startSending('Bonjour')
    backend.emit('Bon')

    session.newConversation()
    expect(session.messages).toEqual([])
    expect(session.replying).toBe(false)

    backend.emit('jour !')
    await session.openConversation(CONVERSATION_ID)

    expect(session.replying).toBe(true)
    expect(session.messages.at(-1)).toMatchObject({ text: 'Bonjour !', streaming: true })

    backend.emit(' Ça va ?')
    expect(session.messages.at(-1)?.text).toBe('Bonjour ! Ça va ?')

    backend.finishReply()
    await sending
    expect(session.replying).toBe(false)
    expect(session.messages.at(-1)).toMatchObject({ text: 'Bonjour ! Ça va ?', streaming: false })
  })

  it('leaves the shown conversation alone when the hidden reply ends', async () => {
    const other = backend.addConversation({ title: 'Other', messages: exchange('Hi', 'Hello') })
    const { sending } = await startSending('Bonjour')
    await session.openConversation(other)

    backend.emit('Salut')
    backend.finishReply()
    await sending

    expect(session.openId).toBe(other)
    expect(shownTexts()).toEqual(['Hi', 'Hello'])
  })

  it('lets another conversation ask meanwhile; its reply waits its turn', async () => {
    const first = await startSending('Bonjour')
    session.newConversation()

    const second = await startSending('Salut')
    const secondId = 'conversation-2'

    expect(session.openId).toBe(secondId)
    expect(stateOf(CONVERSATION_ID)).toBe('generating')
    expect(stateOf(secondId)).toBe('queued')
    expect(session.waiting).toBe(true)
    expect(session.replying).toBe(true)
    expect(session.canSend).toBe(false)

    backend.finishReply()
    await first.sending
    expect(stateOf(secondId)).toBe('generating')
    expect(session.waiting).toBe(false)

    backend.emit('Coucou')
    backend.finishReply()
    await second.sending
    expect(shownTexts()).toEqual(['Salut', 'Coucou'])
    expect(session.canSend).toBe(true)
  })

  it('stops the reply of the conversation shown, not another', async () => {
    await startSending('Bonjour')
    session.newConversation()
    await startSending('Salut')

    await session.stop()

    expect(backend.stops).toEqual(['conversation-2'])
  })

  it('shows a failed reply’s error in its own conversation only', async () => {
    const { sending } = await startSending('Bonjour')
    session.newConversation()

    backend.failReply('context_too_long')
    await sending
    expect(session.error).toBeNull()

    await session.openConversation(CONVERSATION_ID)
    expect(session.error).toBe('context_too_long')
  })

  it('cannot change the model while any conversation waits for or receives a reply', async () => {
    const { sending } = await startSending('Bonjour')
    session.newConversation()

    expect(session.canChooseModel).toBe(false)

    backend.finishReply()
    await sending
    expect(session.canChooseModel).toBe(true)
  })
})

describe('renaming a conversation', () => {
  let id: string

  beforeEach(async () => {
    id = backend.addConversation({ title: 'Crêpes' })
    await session.start()
  })

  it('gives it the new title', async () => {
    await session.renameConversation(id, 'Pancakes')

    expect(backend.renames).toEqual([{ conversationId: id, title: 'Pancakes' }])
    expect(session.conversations[0].title).toBe('Pancakes')
  })

  it('keeps the old title when the new one is blank', async () => {
    await session.renameConversation(id, '   ')

    expect(backend.renames).toEqual([])
    expect(session.conversations[0].title).toBe('Crêpes')
    expect(session.error).toBeNull()
  })

  it('does not ask the worker when the title has not changed', async () => {
    await session.renameConversation(id, ' Crêpes ')

    expect(backend.renames).toEqual([])
  })

  it('reports a refused title and shows the stored one again', async () => {
    backend.renameConversation = () => Promise.reject('title_too_long')

    await session.renameConversation(id, 'Far too long')

    expect(session.error).toBe('title_too_long')
    expect(session.conversations[0].title).toBe('Crêpes')
  })
})

describe('deleting a conversation', () => {
  let crepes: string
  let trip: string

  beforeEach(async () => {
    crepes = backend.addConversation({ title: 'Crêpes', messages: exchange('Crêpes?', 'Flour.') })
    trip = backend.addConversation({ title: 'Trip' })
    await session.start()
    await loadAModel()
  })

  it('takes it off the list', async () => {
    await session.deleteConversation(crepes)

    expect(backend.deletions).toEqual([crepes])
    expect(listed()).toEqual([trip])
  })

  it('shows a new conversation in place of the open one, and forgets it', async () => {
    await session.openConversation(crepes)

    await session.deleteConversation(crepes)

    expect(session.openId).toBeNull()
    expect(session.messages).toEqual([])
    expect(readStored(LAST_CONVERSATION_KEY)).toBeNull()
  })

  it('keeps the open conversation on screen when another one is deleted', async () => {
    await session.openConversation(crepes)

    await session.deleteConversation(trip)

    expect(session.openId).toBe(crepes)
    expect(shownTexts()).toEqual(['Crêpes?', 'Flour.'])
  })

  it('drops its reply in progress quietly', async () => {
    await session.openConversation(crepes)
    const { sending } = await startSending('Eggs?')
    backend.emit('Two')

    await session.deleteConversation(crepes)
    await sending

    expect(session.error).toBeNull()
    expect(session.replying).toBe(false)
    expect(session.canChooseModel).toBe(true)
    expect(listed()).toEqual([trip])
  })

  it('reports a deletion that failed and keeps the conversation', async () => {
    await session.openConversation(crepes)
    backend.deleteConversation = () => Promise.reject('storage_failure')

    await session.deleteConversation(crepes)

    expect(session.error).toBe('storage_failure')
    expect(session.openId).toBe(crepes)
    expect(listed()).toContain(crepes)
  })
})

describe('the room a conversation takes in the model’s window', () => {
  /** The first conversation takes 13,000 tokens of 16,384, too many for the longest reply. */
  const NEARLY_FULL = {
    conversationId: CONVERSATION_ID,
    tokens: 13_000,
    window: 16_384,
    nearlyFull: true,
  }

  beforeEach(async () => {
    await session.start()
    await loadAModel()
  })

  it('is worth a warning once the next reply may be cut, while there is still room', async () => {
    const { sending } = await startSending('Hello')
    backend.tellContextUse({ ...NEARLY_FULL, tokens: 900, nearlyFull: false })
    expect(session.contextWarning).toBeNull()

    backend.tellContextUse(NEARLY_FULL)

    expect(session.contextWarning).toEqual(NEARLY_FULL)
    backend.finishReply()
    await sending
    expect(session.contextWarning).toEqual(NEARLY_FULL)
  })

  it('belongs to its conversation', async () => {
    const { sending } = await startSending('Hello')
    backend.finishReply()
    await sending
    backend.tellContextUse(NEARLY_FULL)

    session.newConversation()
    expect(session.contextWarning).toBeNull()

    await session.openConversation(CONVERSATION_ID)
    expect(session.contextWarning).toEqual(NEARLY_FULL)
  })

  it('is forgotten with the model: the next one has a window of its own', async () => {
    const { sending } = await startSending('Hello')
    backend.finishReply()
    await sending
    backend.tellContextUse(NEARLY_FULL)

    const loading = session.useModel(OTHER_MODEL)
    await flush()
    backend.finishLoading()
    await loading

    expect(session.contextWarning).toBeNull()
  })

  it('is not told twice when the last reply already says the window is full', async () => {
    const { sending } = await startSending('Hello')
    backend.emit('Hi')
    backend.tellContextUse(NEARLY_FULL)
    backend.finishReply({ interruption: { kind: 'full_context', tokens: 16_384 } })
    await sending

    expect(session.contextWarning).toBeNull()
  })

  it('is no longer listened to once the session is over', async () => {
    const { sending } = await startSending('Hello')
    session.dispose()

    backend.tellContextUse(NEARLY_FULL)

    expect(session.contextWarning).toBeNull()
    backend.finishReply()
    await sending
  })
})
