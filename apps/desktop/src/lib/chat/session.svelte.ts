// The chat screen's state and actions, kept out of the components so that
// they can be tested without rendering anything. It talks to the outside
// world only through a Backend.

import { errorCode, type ErrorCode, type MessageView } from '../api'
import type { Backend } from '../backend'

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

function fileName(path: string): string {
  return path.split(/[\\/]/).pop() ?? path
}

function shown(message: MessageView): ChatMessage {
  return { ...message, streaming: false }
}

/** One conversation with one model, as the chat screen sees it. */
export class ChatSession {
  #backend: Backend
  #model = $state<ModelState>({ status: 'none' })
  #messages = $state<ChatMessage[]>([])
  #generating = $state(false)
  #error = $state<ErrorCode | null>(null)
  /** The conversation shown, once the first message has started it. */
  #conversationId: string | null = null

  constructor(backend: Backend) {
    this.#backend = backend
  }

  /** The model's state. */
  get model(): ModelState {
    return this.#model
  }

  /** The conversation, with the reply being written last. */
  get messages(): readonly ChatMessage[] {
    return this.#messages
  }

  /** Whether the model is writing a reply. */
  get generating(): boolean {
    return this.#generating
  }

  /** The last failure, until it is dismissed or a new action starts. */
  get error(): ErrorCode | null {
    return this.#error
  }

  /** Whether a message can be sent now. */
  get canSend(): boolean {
    return this.#model.status === 'ready' && !this.#generating
  }

  /** Whether another model can be chosen now. */
  get canChooseModel(): boolean {
    return this.#model.status !== 'loading' && !this.#generating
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

  async #load(path: string): Promise<void> {
    const file = fileName(path)
    this.#error = null
    this.#model = { status: 'loading', file }
    try {
      await this.#backend.loadModel(path)
      this.#model = { status: 'ready', file }
    } catch (rejection) {
      // A failed load may have freed the previous model: claim none.
      this.#model = { status: 'none' }
      this.#error = errorCode(rejection)
    }
  }

  /** Sends `text` and streams the reply into the last message. */
  async send(text: string): Promise<void> {
    if (!this.canSend) {
      return
    }
    this.#error = null
    this.#generating = true
    this.#messages.push(
      { role: 'user', text, interrupted: false, streaming: false },
      { role: 'assistant', text: '', interrupted: false, streaming: true },
    )
    // A chunk that would arrive after the reply has ended is dropped.
    let streaming = true
    try {
      const conversationId = await this.#conversation()
      await this.#backend.sendMessage(conversationId, text, (chunk) => {
        if (streaming) {
          this.#appendToReply(chunk)
        }
      })
    } catch (rejection) {
      this.#error = errorCode(rejection)
    } finally {
      streaming = false
      await this.#reloadConversation()
      this.#generating = false
    }
  }

  /** The id of the conversation shown, started now when there is none. */
  async #conversation(): Promise<string> {
    this.#conversationId ??= (await this.#backend.createConversation()).id
    return this.#conversationId
  }

  #appendToReply(chunk: string): void {
    const reply = this.#messages.at(-1)
    if (reply !== undefined) {
      reply.text += chunk
    }
  }

  /** The worker's conversation is the reference: it replaces what was streamed. */
  async #reloadConversation(): Promise<void> {
    if (this.#conversationId === null) {
      // No conversation could be started, so the worker kept nothing.
      this.#messages = []
      return
    }
    try {
      const conversation = await this.#backend.openConversation(this.#conversationId)
      this.#messages = conversation.messages.map(shown)
    } catch (rejection) {
      this.#error ??= errorCode(rejection)
      for (const message of this.#messages) {
        message.streaming = false
      }
    }
  }

  /** Asks the reply in progress to stop; it ends once the worker has stopped. */
  async stop(): Promise<void> {
    if (this.#conversationId === null) {
      return
    }
    try {
      await this.#backend.stopGeneration(this.#conversationId)
    } catch (rejection) {
      this.#error = errorCode(rejection)
    }
  }

  /** Hides the last failure. */
  dismissError(): void {
    this.#error = null
  }
}
