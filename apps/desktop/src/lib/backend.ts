// What the chat screen needs from the outside world, as one interface: the
// app passes the Tauri implementation (`tauriBackend` in api.ts), tests pass
// a fake. The same idea as the ports of libria-application, on the UI side.

import type {
  AccountView,
  CheckedFile,
  ContextUse,
  ConversationSummary,
  ConversationView,
  DownloadRequest,
  DownloadView,
  GenerationStateChange,
  LoadedModel,
  LocalModelView,
  ModelFormat,
  ReplyChunk,
  RepositoryFiles,
  SearchPage,
  RemoteModelView,
  StartupProblem,
  ThinkingChoice,
  TokenPages,
} from './api'

/** Everything the screens ask of the system around them. */
export interface Backend {
  /**
   * Why the app opened without its conversations, or null when it has
   * them; nothing else works when there is a problem.
   */
  startupProblem(): Promise<StartupProblem | null>
  /** Asks the user for a GGUF file; resolves with its path, or null if cancelled. */
  chooseModelFile(): Promise<string | null>
  /** Asks the user for a safetensors model's folder; resolves with its path, or null if cancelled. */
  chooseModelFolder(): Promise<string | null>
  /**
   * Adds the GGUF file or safetensors folder at `path` to the library where
   * it is, once checked; resolves with its entry, or rejects with a `Failure`.
   */
  importModel(path: string): Promise<LocalModelView>
  /**
   * Loads the model of the library at `path`; resolves once it is loaded,
   * with what can be asked of its thinking and what it runs with, or rejects
   * with a `LoadFailure`.
   */
  loadModel(path: string): Promise<LoadedModel>
  /** Every model of the library, in the order they were added. */
  listModels(): Promise<LocalModelView[]>
  /** Takes the model at `path` out of the library, deleting its files if downloaded. */
  removeModel(path: string): Promise<void>
  /**
   * One page of the catalogue's repositories whose name contains `text`,
   * offering a model in `format` (in either when null).
   */
  searchModels(text: string, format: ModelFormat | null, after: string | null): Promise<SearchPage>
  /** The models of `repository`, smallest first. */
  listModelFiles(repository: string): Promise<RepositoryFiles>
  /**
   * The few GGUF versions of the model of `repository` that LibrIA may run,
   * the most downloaded first; none when there is none.
   */
  ggufVersions(repository: string): Promise<RemoteModelView[]>
  /**
   * What the first bytes of the model `file`, read over the network, tell of
   * it; null when they tell nothing.
   */
  checkModelFile(file: DownloadRequest): Promise<CheckedFile | null>
  /** The address of the page of `repository` on Hugging Face, where its terms are accepted. */
  repositoryPage(repository: string): Promise<string>
  /**
   * The user's account on Hugging Face as it was when last checked, or null
   * when they gave no token. Goes nowhere online.
   */
  account(): Promise<AccountView | null>
  /** The addresses where the user makes and revokes tokens. */
  tokenPages(): Promise<TokenPages>
  /** Keeps `token` once Hugging Face accepted it; resolves with its account. */
  saveToken(token: string): Promise<AccountView>
  /**
   * Asks Hugging Face whether it still accepts the token kept; resolves with
   * its account as it is now, or null when there is no token.
   */
  checkToken(): Promise<AccountView | null>
  /** Deletes the token kept; Hugging Face still accepts it. */
  deleteToken(): Promise<void>
  /** Every download not ended yet, in the order asked. */
  listDownloads(): Promise<DownloadView[]>
  /** Queues the download of the model `file`, all its files, whose licence the user accepted. */
  startDownload(file: DownloadRequest): Promise<void>
  /** Pauses the download of `file` in `repository`. */
  pauseDownload(repository: string, file: string): Promise<void>
  /** Queues the paused or failed download of `file` in `repository` again. */
  resumeDownload(repository: string, file: string): Promise<void>
  /** Cancels the download of `file` in `repository`, deleting what arrived. */
  cancelDownload(repository: string, file: string): Promise<void>
  /**
   * Calls `handler` with every download not ended yet, each time the list
   * changes. Resolves with the function that stops listening.
   */
  onDownloadsChange(handler: (downloads: DownloadView[]) => void): Promise<() => void>
  /**
   * Calls `handler` each time a download adds a model to the library.
   * Resolves with the function that stops listening.
   */
  onLibraryChange(handler: () => void): Promise<() => void>
  /** Starts a new, empty conversation, where the model thinks before it answers as `thinking` says. */
  createConversation(thinking: ThinkingChoice): Promise<ConversationView>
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
    onChunk: (chunk: ReplyChunk) => void,
  ): Promise<void>
  /** Has the model go on with the last reply, cut by its length, as `sendMessage` streams one. */
  continueReply(conversationId: string, onChunk: (chunk: ReplyChunk) => void): Promise<void>
  /** Asks the model again for the answer it did not give, as `sendMessage` streams one. */
  retryReply(conversationId: string, onChunk: (chunk: ReplyChunk) => void): Promise<void>
  /** Asks the reply being written to end its reasoning and answer. */
  endReasoning(conversationId: string): Promise<void>
  /** Changes how the model thinks before its next replies in the conversation. */
  setThinking(conversationId: string, thinking: ThinkingChoice): Promise<void>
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
  /**
   * Calls `handler` with how much of the model's window a conversation takes,
   * before each reply and after it. Resolves with the function that stops
   * listening.
   */
  onContextUse(handler: (used: ContextUse) => void): Promise<() => void>
  /** Opens a web link in the user's default browser, outside the app. */
  openLink(url: string): Promise<void>
  /** Puts `text` on the system clipboard. */
  copyText(text: string): Promise<void>
}
