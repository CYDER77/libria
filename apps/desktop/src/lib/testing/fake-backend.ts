// A Backend for tests: no Tauri, no model, no network. It plays the
// worker: it keeps conversations, writes one reply at a time while the
// others wait their turn, and reports each conversation's state as the
// worker does. Each slow call (load, reply) stays pending until the test
// settles it, so a test can look at the screen in the middle of a load or
// of a streamed reply. It also plays the catalogue, the library and the
// downloads, one at a time, which move on only when the test says.

import type {
  AccountView,
  CheckedFile,
  ContextUse,
  ConversationSummary,
  ConversationView,
  DownloadFailure,
  DownloadRequest,
  DownloadView,
  ErrorCode,
  Failure,
  FileChoice,
  GenerationState,
  GenerationStateChange,
  Interruption,
  LoadedModel,
  LoadFailure,
  LocalModelView,
  MessageView,
  ModelFormat,
  ModelSettings,
  Offer,
  PackageFile,
  Quality,
  Reason,
  ReasonCode,
  RemoteModelView,
  ReplyChunk,
  ReplyPart,
  RepositoryFiles,
  Role,
  SearchPage,
  SetAsideFile,
  StartupProblem,
  ThinkingChoice,
  ThinkingControls,
  Verdict,
  TokenPages,
} from '../api'
import { USUAL_THINKING } from '../api'
import type { Backend } from '../backend'

/** A message as the worker gives it: whole and without reasoning, unless `more` says otherwise. */
export function storedMessage(
  role: Role,
  text: string,
  more: Partial<MessageView> = {},
): MessageView {
  return { role, text, reasoning: null, interruption: null, ...more }
}

/** The format of what is at `path`: a GGUF file by its name, a safetensors folder otherwise. */
function formatAt(path: string): ModelFormat {
  return path.endsWith('.gguf') ? 'gguf' : 'safetensors'
}

/** A model imported from `path`, as the library gives it. */
export function importedModel(path: string, sizeBytes = 400_000_000): LocalModelView {
  return {
    path,
    name: path.split('/').pop() ?? path,
    format: formatAt(path),
    sizeBytes,
    addedAt: 0,
    missing: false,
    origin: { kind: 'imported' },
  }
}

/**
 * A model downloaded from `repository`, as the library gives it: the GGUF
 * `file`, or the safetensors model whose main file is `file`, in a folder
 * named after the repository.
 */
export function downloadedModel(
  repository: string,
  file: string,
  {
    sizeBytes = 400_000_000,
    licence = 'apache-2.0' as string | null,
    format = formatAt(file) as ModelFormat,
  } = {},
): LocalModelView {
  const path = format === 'gguf' ? `/models/${repository}/${file}` : `/models/${repository}`
  return {
    path,
    name: path.split('/').pop() ?? path,
    format,
    sizeBytes,
    addedAt: 0,
    missing: false,
    origin: { kind: 'downloaded', repository, file, licence },
  }
}

/** The verdict on a model LibrIA runs, with nothing to know first. */
export const USABLE: Verdict = { kind: 'usable', warnings: [] }

/** The verdict on a model of which nothing tells whether LibrIA runs it. */
export const NOT_JUDGED: Verdict = { kind: 'not_judged' }

/** Why a model cannot be run: `code`, and what goes with it. */
export function reason(code: ReasonCode, more: Partial<Reason> = {}): Reason {
  return { name: null, neededBytes: null, availableBytes: null, ...more, code }
}

/** The verdict on a model LibrIA cannot run, for the reason `code`. */
export function unusable(code: ReasonCode, more: Partial<Reason> = {}): Verdict {
  return { kind: 'unusable', reason: reason(code, more) }
}

/** What a repository offers in GGUF files of `architecture`, which LibrIA runs. */
export function ggufOffer(architecture: string | null, verdict: Verdict = USABLE): Offer {
  return { format: 'gguf', architecture, verdict }
}

/** What a repository offers as a safetensors model of `architecture`, which LibrIA runs. */
export function safetensorsOffer(architecture: string | null, verdict: Verdict = USABLE): Offer {
  return { format: 'safetensors', architecture, verdict }
}

/** A repository of the catalogue, published by its owner under Apache 2.0, that LibrIA runs. */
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
    offers: [ggufOffer(null)],
    pageUrl: `https://huggingface.co/${repository}`,
    ...overrides,
  }
}

/** A repository offering a safetensors model of the qwen2 architecture, which LibrIA runs. */
export function safetensorsRepository(
  repository: string,
  overrides: Partial<RemoteModelView> = {},
): RemoteModelView {
  return remoteModel(repository, {
    offers: [safetensorsOffer('qwen2')],
    ...overrides,
  })
}

/** A file kept with Git LFS, checked by its SHA-256. */
function lfsFile(name: string, sizeBytes: number): PackageFile {
  return { name, sizeBytes, checksum: { kind: 'sha256', hex: 'ab'.repeat(32) } }
}

/** A GGUF file LibrIA runs, fitting in memory, never downloaded before. */
export function fileChoice(
  name: string,
  sizeBytes: number,
  overrides: Partial<FileChoice> = {},
): FileChoice {
  return {
    name,
    format: 'gguf',
    sizeBytes,
    quantization: null,
    quality: null,
    verdict: USABLE,
    worthChecking: false,
    memoryFit: 'fits',
    memoryNeeded: Math.round(sizeBytes * 1.2),
    partialBytes: 0,
    files: [lfsFile(name, sizeBytes)],
    ...overrides,
  }
}

/**
 * A safetensors model of `weightsBytes` of weights, with its configuration
 * and tokenizer, fitting in memory, never downloaded before.
 */
export function safetensorsChoice(
  weightsBytes: number,
  overrides: Partial<FileChoice> = {},
): FileChoice {
  const blob = (name: string, sizeBytes: number): PackageFile => ({
    name,
    sizeBytes,
    checksum: { kind: 'git_blob_sha1', hex: 'cd'.repeat(20) },
  })
  const files = [
    lfsFile('model.safetensors', weightsBytes),
    blob('config.json', 600),
    blob('tokenizer.json', 7_000_000),
    blob('tokenizer_config.json', 7_000),
  ]
  return {
    name: 'model.safetensors',
    format: 'safetensors',
    sizeBytes: files.reduce((total, file) => total + file.sizeBytes, 0),
    quantization: null,
    quality: 'unquantized',
    verdict: USABLE,
    worthChecking: false,
    memoryFit: 'fits',
    memoryNeeded: Math.round(weightsBytes * 1.2),
    partialBytes: 0,
    files,
    ...overrides,
  }
}

/** A GGUF file that LibrIA cannot download as a model, for the reason `code`. */
export function setAsideFile(name: string, sizeBytes: number, code: ReasonCode): SetAsideFile {
  return { name, format: 'gguf', sizeBytes, reason: reason(code) }
}

/** Where the user makes and revokes tokens. */
export const TOKEN_PAGES: TokenPages = {
  create: 'https://huggingface.co/settings/tokens/new',
  manage: 'https://huggingface.co/settings/tokens',
}

/** Names a download in the records: "owner/name/file". */
function keyOf(repository: string, file: string): string {
  return `${repository}/${file}`
}

/** What a failure says when there is nothing more to say than its code. */
const CODE_ONLY = { name: null, neededBytes: null, availableBytes: null, details: null }

interface Pending<T = void> {
  resolve: (answer: T) => void
  reject: (failure: ErrorCode | LoadFailure | Error) => void
}

function pending<T = void>(): { promise: Promise<T>; control: Pending<T> } {
  let control: Pending<T> = { resolve: () => {}, reject: () => {} }
  const promise = new Promise<T>((resolve, reject) => {
    control = { resolve, reject }
  })
  return { promise, control }
}

/** What can be asked of the thinking of a model that does not think. */
export const NO_THINKING: ThinkingControls = {
  canBeTurnedOff: false,
  canBeEnded: false,
  efforts: [],
  limits: [],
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
  /** How the model thinks before its next replies here. */
  thinking: ThinkingChoice
  messages: MessageView[]
}

/** A reply asked for and not ended: the first one is being written. */
interface PendingReply {
  conversationId: string
  onChunk: (chunk: ReplyChunk) => void
  /** What was streamed of it, after what the reply it goes on with held. */
  reasoning: string
  text: string
  /** Whether it takes the place of the last reply instead of adding one. */
  replaces: boolean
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
  /** What the folder dialog returns; null plays a cancelled dialog. */
  folderAnswer: string | null = '/home/user/models/Qwen2.5-0.5B-Instruct'
  /** Every path it was asked to import, oldest first. */
  readonly imports: string[] = []
  /** When set, every import is refused with it. */
  importFailure: (Partial<Failure> & { code: ErrorCode }) | null = null
  /** Every path it was asked to load, oldest first. */
  readonly loads: string[] = []
  /** What can be asked of the thinking of the models it loads. */
  thinkingControls: ThinkingControls = NO_THINKING
  /** What the next model loaded runs with. */
  modelSettings: ModelSettings | null = null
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
  /** The conversation of each reply it was asked to go on with, oldest first. */
  readonly continued: string[] = []
  /** The conversation of each reply it was asked to try again, oldest first. */
  readonly retried: string[] = []
  /** The conversation of each reasoning it was asked to end, oldest first. */
  readonly endedReasonings: string[] = []
  /** When set, every choice to think or not is refused with this code. */
  thinkingFailure: ErrorCode | null = null
  /** The chunk callback of the last message sent, kept after the reply ends. */
  lastOnChunk: ((chunk: ReplyChunk) => void) | null = null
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
  readonly searches: { text: string; format: ModelFormat | null; after: string | null }[] = []
  /** The files of each repository, by its id. */
  readonly repositoryFiles = new Map<string, RepositoryFiles>()
  /** When set, every listing of files fails with this code. */
  filesFailure: ErrorCode | null = null
  /** The repository of each listing of files asked, oldest first. */
  readonly fileListings: string[] = []
  /** The GGUF versions of the model of each repository, by its id. */
  readonly versions = new Map<string, RemoteModelView[]>()
  /** When set, looking for GGUF versions fails with this code. */
  versionsFailure: ErrorCode | null = null
  /** The repository of each search for GGUF versions, oldest first. */
  readonly versionSearches: string[] = []
  /** Every file it was asked to check, oldest first. */
  readonly checks: DownloadRequest[] = []
  /** The account of each token Hugging Face accepts, by token. */
  readonly accounts = new Map<string, AccountView>()
  /** The token kept in the keychain, with its account when last checked. */
  keptToken: { token: string; account: AccountView } | null = null
  /** When set, everything asked of the keychain fails with this code. */
  keychainFailure: ErrorCode | null = null
  /** When set, everything asked of Hugging Face about a token fails with this code. */
  accountsFailure: ErrorCode | null = null
  /** How many times Hugging Face was asked whose a token is. */
  tokenChecks = 0
  /** The downloads not ended, in the order asked: the first one waiting runs. */
  downloads: DownloadView[] = []
  /** Every download asked, oldest first. */
  readonly downloadRequests: DownloadRequest[] = []
  /** "owner/name/file" of each download paused, oldest first. */
  readonly pauses: string[] = []
  /** "owner/name/file" of each download resumed, oldest first. */
  readonly resumes: string[] = []
  /** "owner/name/file" of each download cancelled, oldest first. */
  readonly cancels: string[] = []

  #load: Pending<LoadedModel> | null = null
  #check: Pending<CheckedFile | null> | null = null
  #replies: PendingReply[] = []
  #listeners = new Set<(change: GenerationStateChange) => void>()
  #contextListeners = new Set<(used: ContextUse) => void>()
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
    thinking = USUAL_THINKING,
    messages = [],
  }: {
    title?: string | null
    updatedAt?: number
    thinking?: ThinkingChoice
    messages?: MessageView[]
  } = {}): string {
    this.#stored += 1
    const id = `stored-${this.#stored}`
    this.conversations.push({ id, title, updatedAt, state: 'idle', thinking, messages })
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

  chooseModelFolder(): Promise<string | null> {
    return Promise.resolve(this.folderAnswer)
  }

  /** Imports at once: the entry is the file where it is, named after it. */
  importModel(path: string): Promise<LocalModelView> {
    this.imports.push(path)
    if (this.importFailure !== null) {
      return Promise.reject({ ...CODE_ONLY, ...this.importFailure })
    }
    const model = this.library.find((entry) => entry.path === path) ?? importedModel(path)
    if (!this.library.includes(model)) {
      this.library.push(model)
    }
    return Promise.resolve({ ...model })
  }

  loadModel(path: string): Promise<LoadedModel> {
    this.loads.push(path)
    const { promise, control } = pending<LoadedModel>()
    this.#load = control
    return promise
  }

  /** Ends the pending load with success. */
  finishLoading(): void {
    this.#load?.resolve({ thinking: { ...this.thinkingControls }, settings: this.modelSettings })
    this.#load = null
  }

  /**
   * Ends the pending load with `code`, and with `more` as the worker tells
   * it: unless it says otherwise, no model is loaded any more.
   */
  failLoading(code: ErrorCode, more: Partial<LoadFailure> = {}): void {
    this.#load?.reject({ ...CODE_ONLY, modelKept: false, ...more, code })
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

  /**
   * Pages of `pageSize` repositories whose id contains `text` and that
   * offer `format`; the cursor is a position.
   */
  searchModels(text: string, format: ModelFormat | null, after: string | null): Promise<SearchPage> {
    this.searches.push({ text, format, after })
    if (this.searchFailure !== null) {
      return Promise.reject(this.searchFailure)
    }
    const found = this.catalogue.filter(
      ({ repository, offers }) =>
        repository.toLowerCase().includes(text.toLowerCase()) &&
        (format === null || offers.some((offer) => offer.format === format)),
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

  ggufVersions(repository: string): Promise<RemoteModelView[]> {
    this.versionSearches.push(repository)
    if (this.versionsFailure !== null) {
      return Promise.reject(this.versionsFailure)
    }
    return Promise.resolve(structuredClone(this.versions.get(repository) ?? []))
  }

  checkModelFile(file: DownloadRequest): Promise<CheckedFile | null> {
    this.checks.push(file)
    const { promise, control } = pending<CheckedFile | null>()
    this.#check = control
    return promise
  }

  /** Ends the pending check of a file, whose header gives `verdict` and `quality`. */
  finishCheck(verdict: Verdict, quality: Quality | null = null): void {
    this.#check?.resolve({ verdict, quality })
    this.#check = null
  }

  /** Ends the pending check of a file whose header is too long to read. */
  finishCheckWithNothing(): void {
    this.#check?.resolve(null)
    this.#check = null
  }

  /** Ends the pending check of a file with `code`: nothing was learnt. */
  failCheck(code: ErrorCode): void {
    this.#check?.reject(code)
    this.#check = null
  }

  repositoryPage(repository: string): Promise<string> {
    return Promise.resolve(`https://huggingface.co/${repository}`)
  }

  account(): Promise<AccountView | null> {
    if (this.keychainFailure !== null) {
      return Promise.reject(this.keychainFailure)
    }
    return Promise.resolve(this.keptToken === null ? null : { ...this.keptToken.account })
  }

  tokenPages(): Promise<TokenPages> {
    return Promise.resolve({ ...TOKEN_PAGES })
  }

  saveToken(token: string): Promise<AccountView> {
    this.tokenChecks += 1
    const account = this.accounts.get(token.trim())
    if (this.accountsFailure !== null) {
      return Promise.reject(this.accountsFailure)
    }
    if (account === undefined) {
      return Promise.reject('token_refused')
    }
    if (this.keychainFailure !== null) {
      return Promise.reject(this.keychainFailure)
    }
    this.keptToken = { token: token.trim(), account }
    return Promise.resolve({ ...account })
  }

  checkToken(): Promise<AccountView | null> {
    return this.keptToken === null ? Promise.resolve(null) : this.saveToken(this.keptToken.token)
  }

  deleteToken(): Promise<void> {
    if (this.keychainFailure !== null) {
      return Promise.reject(this.keychainFailure)
    }
    this.keptToken = null
    return Promise.resolve()
  }

  listDownloads(): Promise<DownloadView[]> {
    return Promise.resolve(this.#downloadsView())
  }

  /** Queues the download, or resumes it when the worker already has it. */
  startDownload(file: DownloadRequest): Promise<void> {
    this.downloadRequests.push(file)
    const main = file.files[0].name
    const known = this.#download(file.repository, main)
    if (known === undefined) {
      this.downloads.push({
        repository: file.repository,
        file: main,
        format: file.format,
        fileCount: file.files.length,
        sizeBytes: file.files.reduce((total, { sizeBytes }) => total + sizeBytes, 0),
        downloadedBytes: 0,
        licence: file.licence,
        state: 'queued',
        failure: null,
        refusal: null,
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
        format: running.format,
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

  /**
   * Stops the download running for good: its first bytes showed a model
   * LibrIA cannot run, for the reason `code`. The next one starts.
   */
  refuseDownload(code: ReasonCode, more: Partial<Reason> = {}): void {
    const running = this.#running()
    if (running !== undefined) {
      running.state = 'refused'
      running.downloadedBytes = 0
      running.refusal = reason(code, more)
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
  createConversation(thinking: ThinkingChoice): Promise<ConversationView> {
    this.created += 1
    const conversation: FakeConversation = {
      id: `conversation-${this.created}`,
      title: null,
      updatedAt: this.#now(),
      state: 'idle',
      thinking,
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
    onChunk: (chunk: ReplyChunk) => void,
  ): Promise<void> {
    this.sent.push({ conversationId, text })
    this.lastOnChunk = onChunk
    const conversation = this.#find(conversationId)
    if (conversation === undefined) {
      return Promise.reject('conversation_not_found')
    }
    conversation.messages.push(storedMessage('user', text))
    conversation.title ??= tidy(text)
    conversation.updatedAt = this.#now()
    return this.#queue({ conversationId, onChunk, reasoning: '', text: '', replaces: false })
  }

  /** Queues the rest of the last reply, which the worker refuses unless its length cut it. */
  continueReply(conversationId: string, onChunk: (chunk: ReplyChunk) => void): Promise<void> {
    this.continued.push(conversationId)
    const last = this.#find(conversationId)?.messages.at(-1)
    if (last?.interruption?.kind !== 'max_tokens') {
      return Promise.reject('internal')
    }
    const { text, reasoning } = last
    return this.#queue({
      conversationId,
      onChunk,
      reasoning: reasoning ?? '',
      text,
      replaces: true,
    })
  }

  /** Queues another reply, which the worker refuses once the last message has its answer. */
  retryReply(conversationId: string, onChunk: (chunk: ReplyChunk) => void): Promise<void> {
    this.retried.push(conversationId)
    const last = this.#find(conversationId)?.messages.at(-1)
    if (last === undefined || (last.role === 'assistant' && last.text !== '')) {
      return Promise.reject('internal')
    }
    const replaces = last.role === 'assistant'
    return this.#queue({ conversationId, onChunk, reasoning: '', text: '', replaces })
  }

  #queue(reply: Omit<PendingReply, 'control'>): Promise<void> {
    const { promise, control } = pending()
    this.#replies.push({ ...reply, control })
    this.changeState(reply.conversationId, this.#replies.length === 1 ? 'generating' : 'queued')
    return promise
  }

  endReasoning(conversationId: string): Promise<void> {
    this.endedReasonings.push(conversationId)
    return Promise.resolve()
  }

  setThinking(conversationId: string, thinking: ThinkingChoice): Promise<void> {
    if (this.thinkingFailure !== null) {
      return Promise.reject(this.thinkingFailure)
    }
    this.conversation(conversationId).thinking = thinking
    return Promise.resolve()
  }

  #reply({ conversationId }: ReplyChoice): PendingReply | undefined {
    return conversationId === undefined
      ? this.#replies[0]
      : this.#replies.find((reply) => reply.conversationId === conversationId)
  }

  /** Streams one piece of the reply being written, or of the one named: of its answer by default. */
  emit(text: string, { part = 'answer', ...choice }: { part?: ReplyPart } & ReplyChoice = {}): void {
    const reply = this.#reply(choice)
    if (reply !== undefined) {
      if (part === 'reasoning') {
        reply.reasoning += text
      } else {
        reply.text += text
      }
      reply.onChunk({ part, text })
    }
  }

  /**
   * Ends the reply being written, or the one named, cut by `interruption`
   * if given. The worker keeps what was streamed, or `kept` for its answer
   * when given, to play a worker whose text differs from what the screen
   * saw; the next reply waiting then starts.
   */
  finishReply({
    interruption = null,
    kept,
    ...choice
  }: { interruption?: Interruption | null; kept?: string } & ReplyChoice = {}): void {
    const reply = this.#reply(choice)
    if (reply !== undefined) {
      const conversation = this.conversation(reply.conversationId)
      this.#keep(reply, conversation, kept ?? reply.text, interruption)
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
      if (reply.text !== '' || reply.reasoning !== '') {
        this.#keep(reply, conversation, reply.text, { kind: 'stopped' })
      }
      this.#end(reply, conversation)
      reply.control.reject(code)
    }
  }

  /** Adds `reply` to `conversation`, or puts it in place of the one it goes on with or tries again. */
  #keep(
    { reasoning, replaces }: PendingReply,
    conversation: FakeConversation,
    text: string,
    interruption: Interruption | null,
  ): void {
    if (replaces) {
      conversation.messages.pop()
    }
    conversation.messages.push(
      storedMessage('assistant', text, { reasoning: reasoning || null, interruption }),
    )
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

  onContextUse(handler: (used: ContextUse) => void): Promise<() => void> {
    this.#contextListeners.add(handler)
    return Promise.resolve(() => {
      this.#contextListeners.delete(handler)
    })
  }

  /** Tells the page how much of the model's window a conversation takes, as the worker does. */
  tellContextUse(used: ContextUse): void {
    for (const listener of this.#contextListeners) {
      listener(used)
    }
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
    thinking: conversation.thinking,
    messages: conversation.messages.map((message) => ({ ...message })),
  }
}
