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
  failureOf,
  loadFailureOf,
  USUAL_THINKING,
  type ContextUse,
  type ConversationSummary,
  type ErrorCode,
  type Failure,
  type GenerationState,
  type GenerationStateChange,
  type LocalModelView,
  type MessageView,
  type ModelSettings,
  type ReplyChunk,
  type StartupProblem,
  type ThinkingChoice,
  type ThinkingControls,
} from '../api'
import type { Backend } from '../backend'
import { readStored, store } from '../storage'
import { adviceFor, type ThinkingAdvice } from './thinking'

/** Where the conversation open when the app last closed is remembered. */
export const LAST_CONVERSATION_KEY = 'libria.lastConversation'

/**
 * Where the model stands, as the screen shows it: its file's name, the
 * path that names it in the library and, once it is ready, what can be
 * asked of its thinking and what it runs with.
 */
export type ModelState =
  | { status: 'none' }
  | { status: 'loading'; file: string; path: string }
  | {
      status: 'ready'
      file: string
      path: string
      thinking: ThinkingControls
      settings: ModelSettings | null
    }

/** A message as the screen shows it. */
export interface ChatMessage extends MessageView {
  /** Whether the model is still writing this reply. */
  streaming: boolean
  /**
   * When the model started to think, in milliseconds since the Unix epoch,
   * while it does; null before, and once it answers.
   */
  thinkingSince: number | null
  /**
   * Whether the user asked the model, still thinking, for its answer: it
   * takes it a few seconds to close its reasoning.
   */
  answerAsked: boolean
}

function shown(message: MessageView): ChatMessage {
  return { ...message, streaming: false, thinkingSince: null, answerAsked: false }
}

/** What a message that was just sent, or a reply not begun, is made of. */
const PLAIN = { reasoning: null, interruption: null, thinkingSince: null, answerAsked: false }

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
  /** How the model thinks before its next replies here; replaced whole. */
  thinking = $state.raw(USUAL_THINKING)
  /** How much of the window of the model loaded it takes, once told. */
  contextUse = $state<ContextUse | null>(null)
  /** Whether it is being read from the worker, to be shown. */
  reading = $state(false)
  /** Why its last reply, or its loading, failed. */
  error = $state<Failure | null>(null)
  /** Set once the user has deleted it: nothing is reloaded or reported for it any more. */
  deleted = false

  constructor(id: string | null) {
    this.id = id
  }
}

/** The conversations with one model, as the chat screen sees them. */
export class ChatSession {
  #backend: Backend
  #clock: () => number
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
  #error = $state<Failure | null>(null)
  /** Counts the list requests, so that only the latest answer is kept. */
  #listRequests = 0
  /** What to call to stop listening to the worker. */
  #stopListening: (() => void)[] = []
  #disposed = false

  /** A session reaching the worker through `backend`, timing the reasoning with `clock` (ms). */
  constructor(backend: Backend, clock: () => number = () => Date.now()) {
    this.#backend = backend
    this.#clock = clock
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

  /** How the model thinks before its next replies in the conversation on screen. */
  get thinking(): ThinkingChoice {
    return this.#shown.thinking
  }

  /** What to change in how the model thinks when it answers nothing; null when there is nothing. */
  get thinkingAdvice(): ThinkingAdvice | null {
    const controls = this.thinkingControls
    return controls === null ? null : adviceFor(this.thinking, controls)
  }

  /** Whether the model thinks now, in the conversation on screen, and can be asked to answer. */
  get canEndReasoning(): boolean {
    const reply = this.#shown.messages.at(-1)
    return this.thinkingControls?.canBeEnded === true && (reply?.thinkingSince ?? null) !== null
  }

  /** Whether the model can go on now with the last reply, which its length had cut. */
  get canContinue(): boolean {
    return this.canSend && this.#shown.messages.at(-1)?.interruption?.kind === 'max_tokens'
  }

  /**
   * Whether the last message on screen got no answer, and none is on its
   * way: it is the user's, or all the model wrote is what it thought.
   */
  get unanswered(): boolean {
    const last = this.#shown.messages.at(-1)
    if (last === undefined || this.replying) {
      return false
    }
    // A reasoning cut by a limit has a way to go on of its own.
    return (
      last.role === 'user' || (last.text.trim() === '' && last.interruption?.kind === 'stopped')
    )
  }

  /** Whether the model can be asked again now for the answer it did not give. */
  get canRetry(): boolean {
    return this.canSend && this.unanswered
  }

  /**
   * How much of the model's window the conversation on screen takes, when
   * its next reply may be cut; null while there is room, and when its last
   * reply already says the window is full.
   */
  get contextWarning(): ContextUse | null {
    const { contextUse, messages } = this.#shown
    const alreadyCut = messages.at(-1)?.interruption?.kind === 'full_context'
    return contextUse?.nearlyFull === true && !alreadyCut ? contextUse : null
  }

  /** What can be asked of the thinking of the model loaded; null without one. */
  get thinkingControls(): ThinkingControls | null {
    return this.#model.status === 'ready' ? this.#model.thinking : null
  }

  /** The last failure, until it is dismissed or a new action starts. */
  get failure(): Failure | null {
    return this.#error ?? this.#shown.error
  }

  /** The code of that failure. */
  get error(): ErrorCode | null {
    return this.failure?.code ?? null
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
      this.#error = failureOf(rejection)
    }
    if (this.#startupProblem !== null) {
      return
    }
    await this.#listen(
      this.#backend.onGenerationStateChange((change) => this.#onStateChange(change)),
    )
    await this.#listen(this.#backend.onContextUse((used) => this.#onContextUse(used)))
    await this.#refresh()
    const last = readStored(LAST_CONVERSATION_KEY)
    if (last !== null && this.#conversations.some(({ id }) => id === last)) {
      await this.openConversation(last)
    }
  }

  /** Stops listening to the worker. */
  dispose(): void {
    this.#disposed = true
    for (const stop of this.#stopListening.splice(0)) {
      stop()
    }
  }

  /** Keeps what `listening` resolves with, to stop listening once the session is over. */
  async #listen(listening: Promise<() => void>): Promise<void> {
    try {
      const stop = await listening
      if (this.#disposed) {
        stop()
      } else {
        this.#stopListening.push(stop)
      }
    } catch (rejection) {
      this.#error = failureOf(rejection)
    }
  }

  #onContextUse(used: ContextUse): void {
    const thread = this.#threads.get(used.conversationId)
    if (thread !== undefined) {
      thread.contextUse = used
    }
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
      this.#error ??= failureOf(rejection)
    }
  }

  /** Loads `model`, from the library, unless another cannot be chosen now. */
  async useModel(model: LocalModelView): Promise<void> {
    // The worker would refuse it as busy.
    if (!this.canChooseModel) {
      return
    }
    this.#error = null
    const before = this.#model
    this.#model = { status: 'loading', file: model.name, path: model.path }
    try {
      const loaded = await this.#backend.loadModel(model.path)
      this.#model = { status: 'ready', file: model.name, path: model.path, ...loaded }
      // Another model counts otherwise, in a window of its own.
      for (const thread of this.#threads.values()) {
        thread.contextUse = null
      }
    } catch (rejection) {
      const failure = loadFailureOf(rejection)
      // A model refused before its load leaves the one before in place.
      this.#model = failure.modelKept ? before : { status: 'none' }
      this.#error = failure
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
    thread.messages.push(
      { ...PLAIN, role: 'user', text, streaming: false },
      { ...PLAIN, role: 'assistant', text: '', streaming: true },
    )
    await this.#receive(thread, async (onChunk) =>
      this.#backend.sendMessage(await this.#started(thread), text, onChunk),
    )
  }

  /** Has the model go on with the last reply of the conversation on screen, in the same message. */
  async continueReply(): Promise<void> {
    const thread = this.#shown
    const reply = thread.messages.at(-1)
    if (!this.canContinue || reply === undefined) {
      return
    }
    reply.interruption = null
    reply.streaming = true
    await this.#receive(thread, async (onChunk) =>
      this.#backend.continueReply(await this.#started(thread), onChunk),
    )
  }

  /**
   * Asks the model again for the answer the conversation on screen lacks;
   * the user's message is not sent twice.
   */
  async retryReply(): Promise<void> {
    if (!this.canRetry) {
      return
    }
    const thread = this.#shown
    // What the model only thought gives its place to the new reply. The
    // worker still has it, should nothing come of this one.
    if (thread.messages.at(-1)?.role === 'assistant') {
      thread.messages.pop()
    }
    thread.messages.push({ ...PLAIN, role: 'assistant', text: '', streaming: true })
    await this.#receive(thread, async (onChunk) =>
      this.#backend.retryReply(await this.#started(thread), onChunk),
    )
  }

  /**
   * Streams the reply `ask` asks for into the last message of `thread`,
   * until it ends, then shows it as the worker kept it.
   */
  async #receive(
    thread: Thread,
    ask: (onChunk: (chunk: ReplyChunk) => void) => Promise<void>,
  ): Promise<void> {
    this.#error = null
    thread.error = null
    thread.replying = true
    this.#replies += 1
    // A chunk that would arrive after the reply has ended is dropped.
    let streaming = true
    try {
      await ask((chunk) => {
        if (streaming) {
          this.#append(thread, chunk)
        }
      })
    } catch (rejection) {
      if (!thread.deleted) {
        thread.error = failureOf(rejection)
      }
    } finally {
      streaming = false
      await this.#reload(thread)
      thread.replying = false
      this.#replies -= 1
      await this.#refresh()
    }
  }

  /** Adds `chunk` to the reply being written in `thread`: to its reasoning or to its answer. */
  #append(thread: Thread, { part, text }: ReplyChunk): void {
    const reply = thread.messages.at(-1)
    if (reply === undefined) {
      return
    }
    if (part === 'reasoning') {
      reply.reasoning = (reply.reasoning ?? '') + text
      reply.thinkingSince ??= this.#clock()
    } else {
      reply.text += text
      reply.thinkingSince = null
    }
  }

  /** The id of `thread`'s conversation, started now when it is a new one. */
  async #started(thread: Thread): Promise<string> {
    if (thread.id === null) {
      const thinking = thread.thinking
      const { id } = await this.#backend.createConversation(thinking)
      thread.id = id
      this.#threads.set(id, thread)
      if (thread === this.#shown) {
        store(LAST_CONVERSATION_KEY, id)
      }
      // The user may have changed their mind while it was being started.
      if (thinking !== thread.thinking) {
        await this.#backend.setThinking(id, thread.thinking)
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
      thread.thinking = conversation.thinking
    } catch (rejection) {
      thread.error ??= failureOf(rejection)
      for (const message of thread.messages) {
        message.streaming = false
        message.thinkingSince = null
        message.answerAsked = false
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
      this.#error = failureOf(rejection)
    }
  }

  /** Asks the model, still thinking in the conversation on screen, for its answer, once. */
  async endReasoning(): Promise<void> {
    const { id, messages } = this.#shown
    const reply = messages.at(-1)
    if (id === null || reply === undefined || reply.answerAsked) {
      return
    }
    reply.answerAsked = true
    try {
      await this.#backend.endReasoning(id)
    } catch (rejection) {
      reply.answerAsked = false
      this.#error = failureOf(rejection)
    }
  }

  /**
   * Changes how the model thinks before its next replies in the conversation
   * on screen; a reply being written goes on as it began.
   */
  async setThinking(thinking: ThinkingChoice): Promise<void> {
    const thread = this.#shown
    const before = thread.thinking
    this.#error = null
    // Shown at once; a conversation not started yet starts with it.
    thread.thinking = thinking
    if (thread.id === null) {
      return
    }
    try {
      await this.#backend.setThinking(thread.id, thinking)
      // Again: the conversation may have been read just before the change.
      thread.thinking = thinking
    } catch (rejection) {
      thread.thinking = before
      this.#error = failureOf(rejection)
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
      this.#error = failureOf(rejection)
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
      const failure = failureOf(rejection)
      // Gone already is what the user asked for.
      if (failure.code !== 'conversation_not_found') {
        if (thread !== undefined) {
          thread.deleted = false
        }
        this.#error = failure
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
