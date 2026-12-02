// A Backend for tests: no Tauri, no model. It plays the worker: it keeps
// conversations, writes one reply at a time while the others wait their
// turn, and reports each conversation's state as the worker does. Each
// slow call (load, reply) stays pending until the test settles it, so a
// test can look at the screen in the middle of a load or of a streamed
// reply.

import type {
  ConversationSummary,
  ConversationView,
  ErrorCode,
  GenerationState,
  GenerationStateChange,
  LocalModelView,
  MessageView,
  StartupProblem,
} from '../api'
import type { Backend } from '../backend'

interface Pending {
  resolve: () => void
  reject: (code: ErrorCode | Error) => void
}

function pending(): { promise: Promise<void>; control: Pending } {
  let control: Pending = { resolve: () => {}, reject: () => {} }
  const promise = new Promise<void>((resolve, reject) => {
    control = { resolve, reject }
  })
  return { promise, control }
}

/** The id of the first conversation a FakeBackend starts. */
export const CONVERSATION_ID = 'conversation-1'

/** A conversation as the fake worker keeps it. */
export interface FakeConversation {
  id: string
  title: string | null
  /** When it last changed, in milliseconds since the Unix epoch. */
  updatedAt: number
  state: GenerationState
  messages: MessageView[]
}

/** A reply asked for and not ended: the first one is being written. */
interface PendingReply {
  conversationId: string
  onChunk: (chunk: string) => void
  text: string
  control: Pending
}

/** Which reply a test acts on: the one being written unless it names another. */
interface ReplyChoice {
  conversationId?: string
}

/** The text as the domain tidies a title: one line, no outer blanks. */
function tidy(text: string): string {
  return text.trim().replace(/\s+/g, ' ')
}

/** A scriptable Backend that records every call. */
export class FakeBackend implements Backend {
  /** Why the app opened without its conversations; null when it has them. */
  startupProblemAnswer: StartupProblem | null = null
  /** What the file dialog returns; null plays a cancelled dialog. */
  dialogAnswer: string | null = '/home/user/models/qwen2.5-0.5b-instruct-q4_k_m.gguf'
  /** Every path it was asked to import, oldest first. */
  readonly imports: string[] = []
  /** When set, every import is refused with this code. */
  importFailure: ErrorCode | null = null
  /** Every path it was asked to load, oldest first. */
  readonly loads: string[] = []
  /** How many conversations it was asked to start. */
  created = 0
  /** Every message it was asked to send, oldest first. */
  readonly sent: { conversationId: string; text: string }[] = []
  /** Every rename it was asked for, oldest first. */
  readonly renames: { conversationId: string; title: string }[] = []
  /** The conversation of each deletion asked for, oldest first. */
  readonly deletions: string[] = []
  /** Every link it was asked to open, oldest first. */
  readonly opened: string[] = []
  /** Every text it was asked to put on the clipboard, oldest first. */
  readonly copied: string[] = []
  /** The conversation of each stop asked for, oldest first. */
  readonly stops: string[] = []
  /** The chunk callback of the last message sent, kept after the reply ends. */
  lastOnChunk: ((chunk: string) => void) | null = null
  /** The worker's conversations, oldest first. */
  readonly conversations: FakeConversation[] = []

  #load: Pending | null = null
  #replies: PendingReply[] = []
  #listeners = new Set<(change: GenerationStateChange) => void>()
  #lastTime = 0
  #stored = 0

  /** The real time, but always later than the time it gave before. */
  #now(): number {
    this.#lastTime = Math.max(Date.now(), this.#lastTime + 1)
    return this.#lastTime
  }

  /**
   * Adds a conversation as an earlier run of the app left it, named
   * `stored-1`, `stored-2`…; returns its id.
   */
  addConversation({
    title = null,
    updatedAt = this.#now(),
    messages = [],
  }: { title?: string | null; updatedAt?: number; messages?: MessageView[] } = {}): string {
    this.#stored += 1
    const id = `stored-${this.#stored}`
    this.conversations.push({ id, title, updatedAt, state: 'idle', messages })
    return id
  }

  /** The conversation `id` as the worker keeps it. */
  conversation(id: string = CONVERSATION_ID): FakeConversation {
    const found = this.#find(id)
    if (found === undefined) {
      throw new Error(`the fake worker has no conversation ${id}`)
    }
    return found
  }

  #find(id: string): FakeConversation | undefined {
    return this.conversations.find((conversation) => conversation.id === id)
  }

  chooseModelFile(): Promise<string | null> {
    return Promise.resolve(this.dialogAnswer)
  }

  /** Imports at once: the entry is the file where it is, named after it. */
  importModel(path: string): Promise<LocalModelView> {
    this.imports.push(path)
    if (this.importFailure !== null) {
      return Promise.reject(this.importFailure)
    }
    const name = path.split('/').pop() ?? path
    return Promise.resolve({ path, name })
  }

  loadModel(path: string): Promise<void> {
    this.loads.push(path)
    const { promise, control } = pending()
    this.#load = control
    return promise
  }

  /** Ends the pending load with success. */
  finishLoading(): void {
    this.#load?.resolve()
    this.#load = null
  }

  /** Ends the pending load with `code`, as a Tauri command rejects. */
  failLoading(code: ErrorCode): void {
    this.#load?.reject(code)
    this.#load = null
  }

  /** Starts a conversation, named `conversation-1`, `conversation-2`… */
  createConversation(): Promise<ConversationView> {
    this.created += 1
    const conversation: FakeConversation = {
      id: `conversation-${this.created}`,
      title: null,
      updatedAt: this.#now(),
      state: 'idle',
      messages: [],
    }
    this.conversations.push(conversation)
    return Promise.resolve(view(conversation))
  }

  startupProblem(): Promise<StartupProblem | null> {
    return Promise.resolve(this.startupProblemAnswer)
  }

  listConversations(): Promise<ConversationSummary[]> {
    const summaries = this.conversations.map(({ id, title, updatedAt, state }) => ({
      id,
      title,
      updatedAt,
      state,
    }))
    return Promise.resolve(summaries.sort((a, b) => b.updatedAt - a.updatedAt))
  }

  openConversation(conversationId: string): Promise<ConversationView> {
    const conversation = this.#find(conversationId)
    if (conversation === undefined) {
      return Promise.reject('conversation_not_found')
    }
    return Promise.resolve(view(conversation))
  }

  renameConversation(conversationId: string, title: string): Promise<void> {
    this.renames.push({ conversationId, title })
    const conversation = this.#find(conversationId)
    if (conversation === undefined) {
      return Promise.reject('conversation_not_found')
    }
    if (tidy(title) === '') {
      return Promise.reject('empty_title')
    }
    conversation.title = tidy(title)
    return Promise.resolve()
  }

  /** Deletes the conversation; its reply, waiting or being written, is dropped. */
  deleteConversation(conversationId: string): Promise<void> {
    this.deletions.push(conversationId)
    const index = this.conversations.findIndex(({ id }) => id === conversationId)
    if (index === -1) {
      return Promise.reject('conversation_not_found')
    }
    const [conversation] = this.conversations.splice(index, 1)
    const reply = this.#replies.find((pending) => pending.conversationId === conversationId)
    if (reply !== undefined) {
      // The worker tells the waiting page that the reply ended, with nothing to add.
      this.#end(reply, conversation)
      reply.control.resolve()
    }
    return Promise.resolve()
  }

  /**
   * Saves the user's message, then queues the reply: written at once when
   * no other reply is, else after the others.
   */
  sendMessage(
    conversationId: string,
    text: string,
    onChunk: (chunk: string) => void,
  ): Promise<void> {
    this.sent.push({ conversationId, text })
    this.lastOnChunk = onChunk
    const conversation = this.#find(conversationId)
    if (conversation === undefined) {
      return Promise.reject('conversation_not_found')
    }
    conversation.messages.push({ role: 'user', text, interrupted: false })
    conversation.title ??= tidy(text)
    conversation.updatedAt = this.#now()
    const { promise, control } = pending()
    this.#replies.push({ conversationId, onChunk, text: '', control })
    this.changeState(conversationId, this.#replies.length === 1 ? 'generating' : 'queued')
    return promise
  }

  #reply({ conversationId }: ReplyChoice): PendingReply | undefined {
    return conversationId === undefined
      ? this.#replies[0]
      : this.#replies.find((reply) => reply.conversationId === conversationId)
  }

  /** Streams one piece of the reply being written, or of the one named. */
  emit(chunk: string, choice: ReplyChoice = {}): void {
    const reply = this.#reply(choice)
    if (reply !== undefined) {
      reply.text += chunk
      reply.onChunk(chunk)
    }
  }

  /**
   * Ends the reply being written, or the one named. The worker keeps what
   * was streamed, or `kept` when given, to play a worker whose text differs
   * from what the screen saw; the next reply waiting then starts.
   */
  finishReply({
    interrupted = false,
    kept,
    ...choice
  }: { interrupted?: boolean; kept?: string } & ReplyChoice = {}): void {
    const reply = this.#reply(choice)
    if (reply !== undefined) {
      const conversation = this.conversation(reply.conversationId)
      conversation.messages.push({ role: 'assistant', text: kept ?? reply.text, interrupted })
      conversation.updatedAt = this.#now()
      this.#end(reply, conversation)
      reply.control.resolve()
    }
  }

  /** Ends the reply being written, or the one named, with `code`; the worker keeps what was streamed. */
  failReply(code: ErrorCode, choice: ReplyChoice = {}): void {
    const reply = this.#reply(choice)
    if (reply !== undefined) {
      const conversation = this.conversation(reply.conversationId)
      if (reply.text !== '') {
        conversation.messages.push({ role: 'assistant', text: reply.text, interrupted: true })
      }
      this.#end(reply, conversation)
      reply.control.reject(code)
    }
  }

  /** Takes `reply` off the queue, and starts the next one if it was being written. */
  #end(reply: PendingReply, conversation: FakeConversation): void {
    const wasWritten = this.#replies[0] === reply
    this.#replies = this.#replies.filter((pending) => pending !== reply)
    if (this.#find(conversation.id) !== undefined) {
      this.changeState(conversation.id, 'idle')
    }
    const next = this.#replies[0]
    if (wasWritten && next !== undefined) {
      this.changeState(next.conversationId, 'generating')
    }
  }

  stopGeneration(conversationId: string): Promise<void> {
    this.stops.push(conversationId)
    return Promise.resolve()
  }

  onGenerationStateChange(
    handler: (change: GenerationStateChange) => void,
  ): Promise<() => void> {
    this.#listeners.add(handler)
    return Promise.resolve(() => {
      this.#listeners.delete(handler)
    })
  }

  /** Moves the conversation to `state` and tells the page, as the worker does. */
  changeState(conversationId: string, state: GenerationState): void {
    const conversation = this.#find(conversationId)
    if (conversation !== undefined) {
      conversation.state = state
    }
    for (const listener of this.#listeners) {
      listener({ conversationId, state })
    }
  }

  /** How many handlers listen to the state changes. */
  get listeners(): number {
    return this.#listeners.size
  }

  openLink(url: string): Promise<void> {
    this.opened.push(url)
    return Promise.resolve()
  }

  copyText(text: string): Promise<void> {
    this.copied.push(text)
    return Promise.resolve()
  }
}

/** A copy of `conversation`, as the worker sends it. */
function view(conversation: FakeConversation): ConversationView {
  return {
    id: conversation.id,
    title: conversation.title,
    state: conversation.state,
    messages: conversation.messages.map((message) => ({ ...message })),
  }
}
