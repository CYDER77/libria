// A Backend for tests: no Tauri, no model. Each slow call (load, reply)
// stays pending until the test settles it, so a test can look at the
// screen in the middle of a load or of a streamed reply.

import type { ErrorCode, MessageView } from '../api'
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

/** A scriptable Backend that records every call. */
export class FakeBackend implements Backend {
  /** What the file dialog returns; null plays a cancelled dialog. */
  dialogAnswer: string | null = '/home/user/models/qwen2.5-0.5b-instruct-q4_k_m.gguf'
  /** Every path it was asked to load, oldest first. */
  readonly loads: string[] = []
  /** Every message text it was asked to send, oldest first. */
  readonly sent: string[] = []
  /** Every link it was asked to open, oldest first. */
  readonly opened: string[] = []
  /** Every text it was asked to put on the clipboard, oldest first. */
  readonly copied: string[] = []
  /** How many times it was asked to stop a reply. */
  stops = 0
  /** The chunk callback of the last message sent, kept after the reply ends. */
  lastOnChunk: ((chunk: string) => void) | null = null
  /** The worker's conversation, as `getConversation` reports it. */
  readonly conversation: MessageView[] = []

  #load: Pending | null = null
  #reply: { onChunk: (chunk: string) => void; text: string; control: Pending } | null = null

  chooseModelFile(): Promise<string | null> {
    return Promise.resolve(this.dialogAnswer)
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

  sendMessage(text: string, onChunk: (chunk: string) => void): Promise<void> {
    this.sent.push(text)
    this.lastOnChunk = onChunk
    this.conversation.push({ role: 'user', text, interrupted: false })
    const { promise, control } = pending()
    this.#reply = { onChunk, text: '', control }
    return promise
  }

  /** Streams one piece of the pending reply. */
  emit(chunk: string): void {
    if (this.#reply !== null) {
      this.#reply.text += chunk
      this.#reply.onChunk(chunk)
    }
  }

  /**
   * Ends the pending reply. The worker keeps what was streamed, or `kept`
   * when given, to play a worker whose text differs from what the screen saw.
   */
  finishReply({ interrupted = false, kept }: { interrupted?: boolean; kept?: string } = {}): void {
    if (this.#reply !== null) {
      this.conversation.push({ role: 'assistant', text: kept ?? this.#reply.text, interrupted })
      this.#reply.control.resolve()
      this.#reply = null
    }
  }

  /** Ends the pending reply with `code`; the worker keeps what was streamed. */
  failReply(code: ErrorCode): void {
    if (this.#reply !== null) {
      if (this.#reply.text !== '') {
        this.conversation.push({ role: 'assistant', text: this.#reply.text, interrupted: true })
      }
      this.#reply.control.reject(code)
      this.#reply = null
    }
  }

  stopGeneration(): Promise<void> {
    this.stops += 1
    return Promise.resolve()
  }

  getConversation(): Promise<{ messages: MessageView[] }> {
    return Promise.resolve({ messages: this.conversation.map((message) => ({ ...message })) })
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
