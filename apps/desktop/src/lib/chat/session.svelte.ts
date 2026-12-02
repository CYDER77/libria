// The chat screen's state and actions, kept out of the components so that
// they can be tested without rendering anything. It talks to the outside
// world only through a Backend.
//
// The worker keeps the conversations and is the reference: the list is
// read from it again after each change, and a conversation is read from it
// each time it is opened. The page itself only adds what the worker cannot
// give back: the reply being streamed, until it ends, and why the last
// reply failed. A reply keeps streaming into its own conversation when
// another one is shown.

import {
  errorCode,
  type ConversationSummary,
  type ErrorCode,
  type GenerationState,
  type GenerationStateChange,
  type LocalModelView,
  type MessageView,
  type StartupProblem,
} from '../api'
import type { Backend } from '../backend'
import { readStored, store } from '../storage'

/** Where the conversation open when the app last closed is remembered. */
export const LAST_CONVERSATION_KEY = 'libria.lastConversation'

/** Where the model stands, as the screen shows it. */
export type ModelState =
  | { status: 'none' }
  | { status: 'loading'; file: string }
  | { status: 'ready'; file: string }

/** A message as the screen shows it. */
export interface ChatMessage extends MessageView {
  /** Whether the model is still writing this reply. */
  streaming: boolean
}

function shown(message: MessageView): ChatMessage {
  return { ...message, streaming: false }
}

/**
 * One conversation as the page holds it: its messages, with the reply
 * being streamed last, and how its last reply went.
 */
class Thread {
  /** Null for a new conversation, until its first message starts it. */
  id = $state<string | null>(null)
  messages = $state<ChatMessage[]>([])
  /** Whether a reply asked from this page has not ended yet. */
  replying = $state(false)
  /** Whether it is being read from the worker, to be shown. */
  reading = $state(false)
  /** Why its last reply, or its loading, failed. */
  error = $state<ErrorCode | null>(null)
  /** Set once the user has deleted it: nothing is reloaded or reported for it any more. */
  deleted = false

  constructor(id: string | null) {
    this.id = id
  }
}

/** The conversations with one model, as the chat screen sees them. */
export class ChatSession {
  #backend: Backend
  #startupProblem = $state<StartupProblem | null>(null)
  #model = $state<ModelState>({ status: 'none' })
  #conversations = $state<ConversationSummary[]>([])
  /** The conversation on screen. */
  #shown = $state(new Thread(null))
  /**
   * Every conversation shown since the start, by id, so that one shown
   * again finds its reply in progress and its last failure.
   */
  #threads = new Map<string, Thread>()
  /** How many replies asked from this page have not ended. */
  #replies = $state(0)
  /** A failure that belongs to no conversation (model, list, rename, delete). */
  #error = $state<ErrorCode | null>(null)
  /** Counts the list requests, so that only the latest answer is kept. */
  #listRequests = 0
  #stopListening: (() => void) | null = null
  #disposed = false

  constructor(backend: Backend) {
    this.#backend = backend
  }

  /** Why the app opened without its conversations; null when it has them. */
  get startupProblem(): StartupProblem | null {
    return this.#startupProblem
  }

  /** The model's state. */
  get model(): ModelState {
    return this.#model
  }

  /** Every conversation, in the worker's order: the most recently updated first. */
  get conversations(): readonly ConversationSummary[] {
    return this.#conversations
  }

  /** The id of the conversation on screen; null for a new one not started yet. */
  get openId(): string | null {
    return this.#shown.id
  }

  /** The conversation on screen, with the reply being written last. */
  get messages(): readonly ChatMessage[] {
    return this.#shown.messages
  }

  /** Whether the conversation on screen waits for a reply or receives one. */
  get replying(): boolean {
    return this.#shown.replying || this.#stateOf(this.#shown.id) !== 'idle'
  }

  /** Whether the reply of the conversation on screen waits behind another conversation's. */
  get waiting(): boolean {
    return this.#stateOf(this.#shown.id) === 'queued'
  }

  /** The last failure, until it is dismissed or a new action starts. */
  get error(): ErrorCode | null {
    return this.#error ?? this.#shown.error
  }

  /** Whether a message can be sent now. */
  get canSend(): boolean {
    // A message sent before the conversation is read would be shown alone,
    // then wiped out by what the worker answers.
    return this.#model.status === 'ready' && !this.replying && !this.#shown.reading
  }

  /**
   * Whether another model can be chosen now: not while one loads, nor
   * while any conversation waits for a reply or receives one, which the
   * worker would refuse.
   */
  get canChooseModel(): boolean {
    return (
      this.#model.status !== 'loading' &&
      this.#replies === 0 &&
      this.#conversations.every(({ state }) => state === 'idle')
    )
  }

  #stateOf(id: string | null): GenerationState {
    return this.#conversations.find((conversation) => conversation.id === id)?.state ?? 'idle'
  }

  /**
   * Listens to the worker's state changes, lists the conversations and
   * reopens the one open when the app last closed, if it still exists;
   * unless the app opened without its conversations, which is all there
   * is to show then.
   */
  async start(): Promise<void> {
    try {
      this.#startupProblem = await this.#backend.startupProblem()
    } catch (rejection) {
      this.#error = errorCode(rejection)
    }
    if (this.#startupProblem !== null) {
      return
    }
    try {
      const stop = await this.#backend.onGenerationStateChange((change) =>
        this.#onStateChange(change),
      )
      if (this.#disposed) {
        stop()
      } else {
        this.#stopListening = stop
      }
    } catch (rejection) {
      this.#error = errorCode(rejection)
    }
    await this.#refresh()
    const last = readStored(LAST_CONVERSATION_KEY)
    if (last !== null && this.#conversations.some(({ id }) => id === last)) {
      await this.openConversation(last)
    }
  }

  /** Stops listening to the worker. */
  dispose(): void {
    this.#disposed = true
    this.#stopListening?.()
    this.#stopListening = null
  }

  #onStateChange({ conversationId, state }: GenerationStateChange): void {
    const summary = this.#conversations.find(({ id }) => id === conversationId)
    if (summary !== undefined) {
      summary.state = state
    }
    // A reply that starts follows a message just saved, one that ends a
    // reply just saved: titles and order may have changed.
    void this.#refresh()
  }

  /** Reads the list from the worker again. */
  async #refresh(): Promise<void> {
    this.#listRequests += 1
    const request = this.#listRequests
    try {
      const conversations = await this.#backend.listConversations()
      // An older request answered late must not undo a newer one.
      if (request === this.#listRequests) {
        this.#conversations = conversations
      }
    } catch (rejection) {
      this.#error ??= errorCode(rejection)
    }
  }

  /** Asks the user for a model file and loads it, unless that cannot be done now. */
  async chooseModel(): Promise<void> {
    // The worker would refuse it as busy, and the failed load would then
    // claim that no model is loaded while one is still running.
    if (!this.canChooseModel) {
      return
    }
    try {
      const path = await this.#backend.chooseModelFile()
      if (path !== null) {
        await this.#load(path)
      }
    } catch (rejection) {
      this.#error = errorCode(rejection)
    }
  }

  /** Adds the file at `path` to the library, then loads it from there. */
  async #load(path: string): Promise<void> {
    this.#error = null
    let model: LocalModelView
    try {
      model = await this.#backend.importModel(path)
    } catch (rejection) {
      // Nothing was loaded: the model in use, if any, stays.
      this.#error = errorCode(rejection)
      return
    }
    this.#model = { status: 'loading', file: model.name }
    try {
      await this.#backend.loadModel(model.path)
      this.#model = { status: 'ready', file: model.name }
    } catch (rejection) {
      // A failed load may have freed the previous model: claim none.
      this.#model = { status: 'none' }
      this.#error = errorCode(rejection)
    }
  }

  /** Shows the conversation `id`, and remembers it for the next start. */
  async openConversation(id: string): Promise<void> {
    if (this.#shown.id === id) {
      return
    }
    this.#error = null
    store(LAST_CONVERSATION_KEY, id)
    let thread = this.#threads.get(id)
    if (thread === undefined) {
      thread = new Thread(id)
      this.#threads.set(id, thread)
    }
    this.#shown = thread
    // The worker does not hold a reply being streamed yet: the page does.
    if (!thread.replying) {
      thread.reading = true
      await this.#reload(thread)
      thread.reading = false
    }
  }

  /** Shows a new, empty conversation; nothing is saved until its first message. */
  newConversation(): void {
    this.#error = null
    this.#showNew()
  }

  #showNew(): void {
    this.#shown = new Thread(null)
    store(LAST_CONVERSATION_KEY, null)
  }

  /** Sends `text` in the conversation on screen and streams the reply into it. */
  async send(text: string): Promise<void> {
    if (!this.canSend) {
      return
    }
    const thread = this.#shown
    this.#error = null
    thread.error = null
    thread.replying = true
    this.#replies += 1
    thread.messages.push(
      { role: 'user', text, interrupted: false, streaming: false },
      { role: 'assistant', text: '', interrupted: false, streaming: true },
    )
    // A chunk that would arrive after the reply has ended is dropped.
    let streaming = true
    try {
      const id = await this.#started(thread)
      await this.#backend.sendMessage(id, text, (chunk) => {
        if (streaming) {
          appendToReply(thread, chunk)
        }
      })
    } catch (rejection) {
      if (!thread.deleted) {
        thread.error = errorCode(rejection)
      }
    } finally {
      streaming = false
      await this.#reload(thread)
      thread.replying = false
      this.#replies -= 1
      await this.#refresh()
    }
  }

  /** The id of `thread`'s conversation, started now when it is a new one. */
  async #started(thread: Thread): Promise<string> {
    if (thread.id === null) {
      thread.id = (await this.#backend.createConversation()).id
      this.#threads.set(thread.id, thread)
      if (thread === this.#shown) {
        store(LAST_CONVERSATION_KEY, thread.id)
      }
    }
    return thread.id
  }

  /**
   * The worker's conversation is the reference: it replaces what the page
   * holds. Read when a conversation is opened, and once its reply ends.
   */
  async #reload(thread: Thread): Promise<void> {
    if (thread.deleted) {
      return
    }
    if (thread.id === null) {
      // No conversation could be started, so the worker kept nothing.
      thread.messages = []
      return
    }
    try {
      const conversation = await this.#backend.openConversation(thread.id)
      thread.messages = conversation.messages.map(shown)
    } catch (rejection) {
      thread.error ??= errorCode(rejection)
      for (const message of thread.messages) {
        message.streaming = false
      }
    }
  }

  /** Asks the reply of the conversation on screen to stop, or withdraws it if it still waits. */
  async stop(): Promise<void> {
    const id = this.#shown.id
    if (id === null) {
      return
    }
    try {
      await this.#backend.stopGeneration(id)
    } catch (rejection) {
      this.#error = errorCode(rejection)
    }
  }

  /**
   * Gives the conversation `id` the title the user typed. A blank title
   * keeps the old one: clearing the field is not a way to lose it.
   */
  async renameConversation(id: string, title: string): Promise<void> {
    this.#error = null
    const wanted = title.trim()
    const summary = this.#conversations.find((conversation) => conversation.id === id)
    if (wanted === '' || wanted === summary?.title) {
      return
    }
    if (summary !== undefined) {
      // Shown at once; the list read again below brings the title as stored.
      summary.title = wanted
    }
    try {
      await this.#backend.renameConversation(id, wanted)
    } catch (rejection) {
      this.#error = errorCode(rejection)
    }
    await this.#refresh()
  }

  /**
   * Deletes the conversation `id` for good; its reply, if any, is dropped.
   * When it was on screen, a new conversation takes its place.
   */
  async deleteConversation(id: string): Promise<void> {
    this.#error = null
    const thread = this.#threads.get(id)
    // Marked first: the worker may end its reply before answering.
    if (thread !== undefined) {
      thread.deleted = true
    }
    try {
      await this.#backend.deleteConversation(id)
    } catch (rejection) {
      const code = errorCode(rejection)
      // Gone already is what the user asked for.
      if (code !== 'conversation_not_found') {
        if (thread !== undefined) {
          thread.deleted = false
        }
        this.#error = code
        await this.#refresh()
        return
      }
    }
    this.#threads.delete(id)
    if (this.#shown.id === id) {
      this.#showNew()
    }
    this.#conversations = this.#conversations.filter((conversation) => conversation.id !== id)
    await this.#refresh()
  }

  /** Hides the last failure. */
  dismissError(): void {
    this.#error = null
    this.#shown.error = null
  }
}

function appendToReply(thread: Thread, chunk: string): void {
  const reply = thread.messages.at(-1)
  if (reply !== undefined) {
    reply.text += chunk
  }
}
