// What the chat screen needs from the outside world, as one interface: the
// app passes the Tauri implementation (`tauriBackend` in api.ts), tests pass
// a fake. The same idea as the ports of libria-application, on the UI side.

import type {
  ConversationSummary,
  ConversationView,
  GenerationStateChange,
  LocalModelView,
  StartupProblem,
} from './api'

/** Everything the chat screen asks of the system around it. */
export interface Backend {
  /**
   * Why the app opened without its conversations, or null when it has
   * them; nothing else works when there is a problem.
   */
  startupProblem(): Promise<StartupProblem | null>
  /** Asks the user for a GGUF file; resolves with its path, or null if cancelled. */
  chooseModelFile(): Promise<string | null>
  /**
   * Adds the GGUF file at `path` to the library where it is, once checked;
   * resolves with its entry.
   */
  importModel(path: string): Promise<LocalModelView>
  /** Loads the model of the library at `path`; resolves once it is loaded. */
  loadModel(path: string): Promise<void>
  /** Starts a new, empty conversation. */
  createConversation(): Promise<ConversationView>
  /** Every conversation, the most recently updated first. */
  listConversations(): Promise<ConversationSummary[]>
  /** Gives the conversation the title the user chose. */
  renameConversation(conversationId: string, title: string): Promise<void>
  /** Deletes the conversation for good, withdrawing or stopping its reply. */
  deleteConversation(conversationId: string): Promise<void>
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
  /**
   * Calls `handler` each time a conversation's reply starts waiting, starts
   * being written or ends. Resolves with the function that stops listening.
   */
  onGenerationStateChange(
    handler: (change: GenerationStateChange) => void,
  ): Promise<() => void>
  /** Opens a web link in the user's default browser, outside the app. */
  openLink(url: string): Promise<void>
  /** Puts `text` on the system clipboard. */
  copyText(text: string): Promise<void>
}
