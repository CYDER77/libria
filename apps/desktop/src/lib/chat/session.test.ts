import { beforeEach, describe, expect, it, vi } from 'vitest'

import { CONVERSATION_ID, FakeBackend } from '../testing/fake-backend'
import { ChatSession } from './session.svelte'

/** Lets pending promise callbacks run. */
const flush = () => new Promise((resolve) => setTimeout(resolve, 0))

let backend: FakeBackend
let session: ChatSession

beforeEach(() => {
  backend = new FakeBackend()
  session = new ChatSession(backend)
})

async function loadAModel() {
  const loading = session.chooseModel()
  await flush()
  backend.finishLoading()
  await loading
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

describe('choosing a model', () => {
  it('starts with no model, no message and no error', () => {
    expect(session.model).toEqual({ status: 'none' })
    expect(session.messages).toEqual([])
    expect(session.error).toBeNull()
  })

  it('shows the file name while loading, then the model as ready', async () => {
    const loading = session.chooseModel()
    await flush()

    expect(backend.loads).toEqual([backend.dialogAnswer])
    expect(session.model).toEqual({
      status: 'loading',
      file: 'qwen2.5-0.5b-instruct-q4_k_m.gguf',
    })

    backend.finishLoading()
    await loading

    expect(session.model).toEqual({ status: 'ready', file: 'qwen2.5-0.5b-instruct-q4_k_m.gguf' })
  })

  it('does nothing when the dialog is cancelled', async () => {
    backend.dialogAnswer = null

    await session.chooseModel()

    expect(backend.loads).toEqual([])
    expect(session.model).toEqual({ status: 'none' })
  })

  it('reports a failed load and leaves no model', async () => {
    const loading = session.chooseModel()
    await flush()
    backend.failLoading('unsupported_format')
    await loading

    expect(session.model).toEqual({ status: 'none' })
    expect(session.error).toBe('unsupported_format')
  })

  it('cannot choose another model while one is loading or a reply is being written', async () => {
    expect(session.canChooseModel).toBe(true)

    const loading = session.chooseModel()
    await flush()
    expect(session.canChooseModel).toBe(false)

    backend.finishLoading()
    await loading
    void session.send('Bonjour')
    expect(session.canChooseModel).toBe(false)
  })

  it('ignores a second choice while a model is loading', async () => {
    void session.chooseModel()
    await flush()

    void session.chooseModel()
    await flush()

    expect(backend.loads).toHaveLength(1)
  })

  it('ignores a new choice while a reply is being written, keeping the model', async () => {
    await loadAModel()
    void session.send('Bonjour')

    void session.chooseModel()
    await flush()

    expect(backend.loads).toHaveLength(1)
    expect(session.model).toEqual({ status: 'ready', file: 'qwen2.5-0.5b-instruct-q4_k_m.gguf' })
  })

  it('reports an unexpected failure as internal', async () => {
    vi.spyOn(console, 'error').mockImplementation(() => {})
    backend.chooseModelFile = () => Promise.reject(new Error('IPC down'))

    await session.chooseModel()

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

  it('can send only once a model is ready and no reply is being written', async () => {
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
    expect(session.generating).toBe(false)
    expect(session.messages).toEqual([])
    expect(backend.sent).toEqual([])
  })

  it('shows the message and an empty reply being written', () => {
    void session.send('Bonjour')

    expect(session.generating).toBe(true)
    expect(session.messages).toEqual([
      { role: 'user', text: 'Bonjour', interrupted: false, streaming: false },
      { role: 'assistant', text: '', interrupted: false, streaming: true },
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

    expect(session.generating).toBe(false)
    expect(session.messages).toEqual([
      { role: 'user', text: 'Bonjour', interrupted: false, streaming: false },
      { role: 'assistant', text: 'Salut !', interrupted: false, streaming: false },
    ])
  })

  it('ignores a chunk that arrives after the reply has ended', async () => {
    const { sending } = await startSending('Bonjour')
    backend.emit('Salut')
    backend.finishReply()
    await sending

    backend.lastOnChunk?.(' encore')

    expect(session.messages.at(-1)?.text).toBe('Salut')
  })

  it('reports a failed reply and keeps what the worker kept', async () => {
    const { sending } = await startSending('Bonjour')
    backend.emit('Sal')
    backend.failReply('context_too_long')
    await sending

    expect(session.error).toBe('context_too_long')
    expect(session.generating).toBe(false)
    expect(session.messages.at(-1)).toEqual({
      role: 'assistant',
      text: 'Sal',
      interrupted: true,
      streaming: false,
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
    expect(session.generating).toBe(true)

    backend.finishReply({ interrupted: true })
    await sending

    expect(session.generating).toBe(false)
    expect(session.messages.at(-1)).toMatchObject({
      text: 'Il était une fois',
      interrupted: true,
    })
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
    expect(session.generating).toBe(false)
    expect(session.messages.at(-1)).toEqual({
      role: 'assistant',
      text: 'Sal',
      interrupted: false,
      streaming: false,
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
    const loading = session.chooseModel()
    await flush()
    backend.failLoading('model_not_found')
    await loading

    session.dismissError()

    expect(session.error).toBeNull()
  })
})
