// A Backend for tests: no Tauri, no model, no network. It plays the
// worker: it keeps conversations, writes one reply at a time while the
// others wait their turn, and reports each conversation's state as the
// worker does. Each slow call (load, reply) stays pending until the test
// settles it, so a test can look at the screen in the middle of a load or
// of a streamed reply. It also plays the catalogue, the library and the
// downloads, one at a time, which move on only when the test says.

import type {
  ConversationSummary,
  ConversationView,
  DownloadFailure,
  DownloadRequest,
  DownloadView,
  ErrorCode,
  FileChoice,
  GenerationState,
  GenerationStateChange,
  LocalModelView,
  MessageView,
  RemoteModelView,
  RepositoryFiles,
  SearchPage,
  StartupProblem,
} from '../api'
import type { Backend } from '../backend'

/** A model imported from `path`, as the library gives it. */
export function importedModel(path: string, sizeBytes = 400_000_000): LocalModelView {
  return {
    path,
    name: path.split('/').pop() ?? path,
    sizeBytes,
    addedAt: 0,
    missing: false,
    origin: { kind: 'imported' },
  }
}

/** A model downloaded from `repository`, as the library gives it. */
export function downloadedModel(
  repository: string,
  file: string,
  { sizeBytes = 400_000_000, licence = 'apache-2.0' as string | null } = {},
): LocalModelView {
  return {
    path: `/models/${repository}/${file}`,
    name: file,
    sizeBytes,
    addedAt: 0,
    missing: false,
    origin: { kind: 'downloaded', repository, file, licence },
  }
}

/** A repository of the catalogue, published by its owner under Apache 2.0. */
export function remoteModel(
  repository: string,
  overrides: Partial<RemoteModelView> = {},
): RemoteModelView {
  const [author, name] = repository.split('/')
  return {
    repository,
    author,
    name,
    licence: 'apache-2.0',
    downloads: 1_000,
    gated: false,
    pageUrl: `https://huggingface.co/${repository}`,
    ...overrides,
  }
}

/** A file of a repository, fitting in memory, never downloaded before. */
export function fileChoice(
  name: string,
  sizeBytes: number,
  overrides: Partial<FileChoice> = {},
): FileChoice {
  return {
    name,
    sizeBytes,
    quantization: null,
    sha256: 'ab'.repeat(32),
    memoryFit: 'fits',
    partialBytes: 0,
    ...overrides,
  }
}

/** Names a download in the records: "owner/name/file". */
function keyOf(repository: string, file: string): string {
  return `${repository}/${file}`
}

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
  /** The models of the library, in the order added. */
  library: LocalModelView[] = []
  /** When set, listing the library fails with this code. */
  libraryFailure: ErrorCode | null = null
  /** The path of each model it was asked to remove, oldest first. */
  readonly removals: string[] = []
  /** When set, every removal is refused with this code. */
  removeFailure: ErrorCode | null = null
  /** The repositories of the catalogue, most downloaded first. */
  catalogue: RemoteModelView[] = []
  /** How many repositories a page of results holds. */
  pageSize = 20
  /** When set, every search fails with this code. */
  searchFailure: ErrorCode | null = null
  /** Every search asked, oldest first. */
  readonly searches: { text: string; after: string | null }[] = []
  /** The files of each repository, by its id. */
  readonly repositoryFiles = new Map<string, RepositoryFiles>()
  /** When set, every listing of files fails with this code. */
  filesFailure: ErrorCode | null = null
  /** The repository of each listing of files asked, oldest first. */
  readonly fileListings: string[] = []
  /** The downloads not ended, in the order asked: the first one not paused or failed runs. */
  downloads: DownloadView[] = []
  /** Every download asked, oldest first. */
  readonly downloadRequests: DownloadRequest[] = []
  /** "owner/name/file" of each download paused, oldest first. */
  readonly pauses: string[] = []
  /** "owner/name/file" of each download resumed, oldest first. */
  readonly resumes: string[] = []
  /** "owner/name/file" of each download cancelled, oldest first. */
  readonly cancels: string[] = []

  #load: Pending | null = null
  #replies: PendingReply[] = []
  #listeners = new Set<(change: GenerationStateChange) => void>()
  #downloadListeners = new Set<(downloads: DownloadView[]) => void>()
  #libraryListeners = new Set<() => void>()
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
    const model = this.library.find((entry) => entry.path === path) ?? importedModel(path)
    if (!this.library.includes(model)) {
      this.library.push(model)
    }
    return Promise.resolve({ ...model })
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

  listModels(): Promise<LocalModelView[]> {
    if (this.libraryFailure !== null) {
      return Promise.reject(this.libraryFailure)
    }
    return Promise.resolve(this.library.map((model) => ({ ...model })))
  }

  removeModel(path: string): Promise<void> {
    this.removals.push(path)
    if (this.removeFailure !== null) {
      return Promise.reject(this.removeFailure)
    }
    this.library = this.library.filter((model) => model.path !== path)
    return Promise.resolve()
  }

  /** Pages of `pageSize` repositories whose id contains `text`; the cursor is a position. */
  searchModels(text: string, after: string | null): Promise<SearchPage> {
    this.searches.push({ text, after })
    if (this.searchFailure !== null) {
      return Promise.reject(this.searchFailure)
    }
    const found = this.catalogue.filter(({ repository }) =>
      repository.toLowerCase().includes(text.toLowerCase()),
    )
    const start = after === null ? 0 : Number(after)
    const end = start + this.pageSize
    return Promise.resolve({
      models: found.slice(start, end).map((model) => ({ ...model })),
      next: end < found.length ? String(end) : null,
    })
  }

  listModelFiles(repository: string): Promise<RepositoryFiles> {
    this.fileListings.push(repository)
    if (this.filesFailure !== null) {
      return Promise.reject(this.filesFailure)
    }
    const listed = this.repositoryFiles.get(repository)
    if (listed === undefined) {
      return Promise.reject('repository_not_found')
    }
    return Promise.resolve(structuredClone(listed))
  }

  listDownloads(): Promise<DownloadView[]> {
    return Promise.resolve(this.#downloadsView())
  }

  /** Queues the download, or resumes it when the worker already has it. */
  startDownload(file: DownloadRequest): Promise<void> {
    this.downloadRequests.push(file)
    const known = this.#download(file.repository, file.name)
    if (known === undefined) {
      this.downloads.push({
        repository: file.repository,
        file: file.name,
        sizeBytes: file.sizeBytes,
        downloadedBytes: 0,
        licence: file.licence,
        state: 'queued',
        failure: null,
      })
    } else {
      known.state = 'queued'
      known.failure = null
    }
    this.#moveOn()
    return Promise.resolve()
  }

  pauseDownload(repository: string, file: string): Promise<void> {
    this.pauses.push(keyOf(repository, file))
    const download = this.#download(repository, file)
    if (download !== undefined && ['queued', 'downloading'].includes(download.state)) {
      download.state = 'paused'
      this.#moveOn()
    }
    return Promise.resolve()
  }

  resumeDownload(repository: string, file: string): Promise<void> {
    this.resumes.push(keyOf(repository, file))
    const download = this.#download(repository, file)
    if (download !== undefined && ['paused', 'failed'].includes(download.state)) {
      download.state = 'queued'
      download.failure = null
      this.#moveOn()
    }
    return Promise.resolve()
  }

  cancelDownload(repository: string, file: string): Promise<void> {
    this.cancels.push(keyOf(repository, file))
    this.downloads = this.downloads.filter(
      (download) => download.repository !== repository || download.file !== file,
    )
    this.#moveOn()
    return Promise.resolve()
  }

  /** Reports `downloadedBytes` for the download running. */
  progressDownload(downloadedBytes: number): void {
    const running = this.#running()
    if (running !== undefined) {
      running.downloadedBytes = downloadedBytes
      this.pushDownloads()
    }
  }

  /**
   * Ends the download running: its model enters the library, which the
   * page is told, and the next download starts.
   */
  completeDownload(): void {
    const running = this.#running()
    if (running === undefined) {
      return
    }
    this.downloads = this.downloads.filter((download) => download !== running)
    this.library.push(
      downloadedModel(running.repository, running.file, {
        sizeBytes: running.sizeBytes,
        licence: running.licence,
      }),
    )
    this.#moveOn()
    for (const listener of this.#libraryListeners) {
      listener()
    }
  }

  /** Stops the download running on `failure`; the next one starts. */
  failDownload(failure: Partial<DownloadFailure> & { code: ErrorCode }): void {
    const running = this.#running()
    if (running !== undefined) {
      running.state = 'failed'
      running.failure = {
        neededBytes: null,
        availableBytes: null,
        retryAfterSeconds: null,
        ...failure,
      }
      this.#moveOn()
    }
  }

  #download(repository: string, file: string): DownloadView | undefined {
    return this.downloads.find(
      (download) => download.repository === repository && download.file === file,
    )
  }

  #running(): DownloadView | undefined {
    return this.downloads.find(({ state }) => state === 'downloading')
  }

  /** Starts the first download waiting, unless one runs, then tells the page. */
  #moveOn(): void {
    if (this.#running() === undefined) {
      const next = this.downloads.find(({ state }) => state === 'queued')
      if (next !== undefined) {
        next.state = 'downloading'
      }
    }
    this.pushDownloads()
  }

  #downloadsView(): DownloadView[] {
    return structuredClone(this.downloads)
  }

  /** Tells the page every download not ended, as the worker does after each change. */
  pushDownloads(): void {
    for (const listener of this.#downloadListeners) {
      listener(this.#downloadsView())
    }
  }

  onDownloadsChange(handler: (downloads: DownloadView[]) => void): Promise<() => void> {
    this.#downloadListeners.add(handler)
    return Promise.resolve(() => {
      this.#downloadListeners.delete(handler)
    })
  }

  onLibraryChange(handler: () => void): Promise<() => void> {
    this.#libraryListeners.add(handler)
    return Promise.resolve(() => {
      this.#libraryListeners.delete(handler)
    })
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
