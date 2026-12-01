// What the chat screen needs from the outside world, as one interface: the
// app passes the Tauri implementation (`tauriBackend` in api.ts), tests pass
// a fake. The same idea as the ports of libria-application, on the UI side.

import type { ConversationView } from './api'

/** Everything the chat screen asks of the system around it. */
export interface Backend {
  /** Asks the user for a GGUF file; resolves with its path, or null if cancelled. */
  chooseModelFile(): Promise<string | null>
  /** Loads the model at `path`; resolves once it is loaded. */
  loadModel(path: string): Promise<void>
  /** Starts a new, empty conversation. */
  createConversation(): Promise<ConversationView>
  /**
   * Sends `text` in the conversation, streams the reply to `onChunk`;
   * resolves once the reply has ended.
   */
  sendMessage(
    conversationId: string,
    text: string,
    onChunk: (chunk: string) => void,
  ): Promise<void>
  /** Asks the conversation's reply to stop. */
  stopGeneration(conversationId: string): Promise<void>
  /** The conversation as the worker holds it: the reference. */
  openConversation(conversationId: string): Promise<ConversationView>
  /** Opens a web link in the user's default browser, outside the app. */
  openLink(url: string): Promise<void>
  /** Puts `text` on the system clipboard. */
  copyText(text: string): Promise<void>
}
