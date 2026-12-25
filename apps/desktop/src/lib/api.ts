// Typed wrappers around the Tauri commands of src-tauri/src/commands.rs.
// The types below mirror the Rust ones by hand: keep both sides in sync.

import { Channel, invoke } from '@tauri-apps/api/core'
import { listen, type UnlistenFn } from '@tauri-apps/api/event'
import { open } from '@tauri-apps/plugin-dialog'
import { openUrl } from '@tauri-apps/plugin-opener'

import type { Backend } from './backend'
import { i18n } from './i18n'

/** Why a command failed. Mirrors `ErrorCode` in src-tauri/src/error_code.rs. */
export const ERROR_CODES = [
  'empty_message',
  'invalid_model_path',
  'model_not_found',
  'unsupported_format',
  'incomplete_model',
  'damaged_file',
  'companion_file',
  'not_chat_model',
  'missing_model_file',
  'unsupported_architecture',
  'unsupported_quantization',
  'not_enough_memory',
  'no_model_loaded',
  'context_too_long',
  'missing_chat_template',
  'unsupported_chat_template',
  'empty_reply',
  'busy',
  'model_in_use',
  'conversation_not_found',
  'storage_failure',
  'model_not_in_library',
  'library_failure',
  'empty_title',
  'title_too_long',
  'engine_failure',
  'engine_stopped',
  'model_loaded',
  'offline',
  'timed_out',
  'rate_limited',
  'repository_not_found',
  'remote_file_not_found',
  'token_missing',
  'token_refused',
  'terms_not_accepted',
  'invalid_token',
  'keychain_unavailable',
  'keychain_locked',
  'keychain_failure',
  'catalogue_unavailable',
  'network_failure',
  'download_storage_failure',
  'not_enough_disk_space',
  'checksum_mismatch',
  'internal',
] as const

/** One of the stable codes a command rejects with. */
export type ErrorCode = (typeof ERROR_CODES)[number]

/**
 * The most characters a conversation title may have. Mirrors
 * `Title::MAX_CHARS` in libria-domain (a test in src-tauri/src/views.rs
 * compares the two). The worker checks titles anyway: this only lets the
 * title field stop the user before a refusal.
 */
export const TITLE_MAX_CHARS = 80

/**
 * A model's format: one GGUF file, run by llama.cpp, or a folder of
 * safetensors weights, run by candle. Mirrors `FormatView`.
 */
export type ModelFormat = 'gguf' | 'safetensors'

/**
 * Where a model of the library came from: downloaded from a repository of
 * the catalogue, with the licence it declared, or imported from a file or
 * folder the user had. Mirrors `ModelOriginView`.
 */
export type ModelOrigin =
  | {
      kind: 'downloaded'
      repository: string
      /** The path of its main file in the repository. */
      file: string
      licence: string | null
    }
  | { kind: 'imported' }

/**
 * Why something the user asked failed: its code, and for a model that was
 * refused what the worker told more. Mirrors `ModelFailureView`.
 */
export interface Failure {
  code: ErrorCode
  /**
   * What the reason names, if anything: the file missing from a model's
   * folder, its architecture, or the form of its weights.
   */
  name: string | null
  /** For too little memory: the least the model needs, in bytes, when known. */
  neededBytes: number | null
  /** For too little memory: the bytes free, when known. */
  availableBytes: number | null
  /** What the engine said when it failed: technical, in English, for bug reports. */
  details: string | null
}

/** Why a model did not load, and what became of the one before. Mirrors `LoadFailureView`. */
export interface LoadFailure extends Failure {
  /** Whether the model loaded before still is. */
  modelKept: boolean
}

/** A model of the library: a GGUF file or a safetensors folder. Mirrors `LocalModelView`. */
export interface LocalModelView {
  /** Where its file or folder is; names the model in `loadModel` and `removeModel`. */
  path: string
  /** The name of its file or folder, to show. */
  name: string
  format: ModelFormat
  /** The size of all its files. */
  sizeBytes: number
  /** When it entered the library, in milliseconds since the Unix epoch. */
  addedAt: number
  /** Whether its file or folder was gone when the library last looked. */
  missing: boolean
  origin: ModelOrigin
}

/** A repository of the catalogue found by a search. Mirrors `RemoteModelView`. */
export interface RemoteModelView {
  /** "owner/name": names the repository in the other commands. */
  repository: string
  /** Who publishes it: the owner. */
  author: string
  /** The repository's own name. */
  name: string
  /** The licence it declared, as the catalogue names it ("apache-2.0"). */
  licence: string | null
  /** How many times its files were downloaded. */
  downloads: number
  /** Whether its publisher asks users to accept terms first. */
  gated: boolean
  /** What it offers in each format it has models in, never empty. */
  offers: Offer[]
  /** Its page on Hugging Face, where its licence can be read. */
  pageUrl: string
}

/** What a repository offers in one format. Mirrors `OfferView`. */
export interface Offer {
  format: ModelFormat
  /** The architecture of its models in this format ("qwen2"), when the catalogue names it. */
  architecture: string | null
  /** Whether LibrIA can run the best of them, as far as the search tells. */
  verdict: Verdict
}

/**
 * Whether LibrIA can run a model: it can, with what the user should know
 * first; it cannot, with why; or nothing tells yet. Mirrors `VerdictView`.
 */
export type Verdict =
  | { kind: 'usable'; warnings: ModelWarning[] }
  | { kind: 'unusable'; reason: Reason }
  | { kind: 'not_judged' }

/**
 * What the user should know before running a model: its weights are so
 * compressed that it may answer poorly, it reasons before it answers, or
 * the memory free now is short for it. Mirrors `WarningView`.
 */
export type ModelWarning =
  | 'very_coarse_quantization'
  | 'coarse_quantization'
  | 'reasoning_model'
  | 'tight_memory'

/**
 * How much of a model's precision its weights keep, the coarsest first:
 * less than 2 bits each, little more than 2, about 3 or 4, 5 or more, 16 or
 * 32. Mirrors `QualityView`.
 */
export type Quality = 'very_coarse' | 'coarse' | 'balanced' | 'fine' | 'unquantized'

/**
 * What the header of a file tells, read before its download. Mirrors
 * `CheckedFileView`.
 */
export interface CheckedFile {
  /** Whether LibrIA can run it. */
  verdict: Verdict
  /** By the bits its weights really take; null when nothing tells. */
  quality: Quality | null
}

/** The codes of the reasons why a model cannot be run, among the error codes. */
export type ReasonCode = Extract<
  ErrorCode,
  | 'companion_file'
  | 'incomplete_model'
  | 'missing_model_file'
  | 'damaged_file'
  | 'not_chat_model'
  | 'unsupported_architecture'
  | 'unsupported_quantization'
  | 'missing_chat_template'
  | 'unsupported_chat_template'
  | 'token_missing'
  | 'token_refused'
  | 'terms_not_accepted'
  | 'not_enough_memory'
>

/** Why LibrIA cannot run a model of the catalogue. Mirrors `ReasonView`. */
export interface Reason {
  code: ReasonCode
  /** What the reason names, if anything: a file, an architecture, a form of weights. */
  name: string | null
  /** For too little memory: the least the model needs, in bytes. */
  neededBytes: number | null
  /** For too little memory: the bytes the computer has in all. */
  availableBytes: number | null
}

/**
 * The user's account on Hugging Face, by the token LibrIA keeps, which never
 * comes back to the page. Mirrors `AccountView` in src-tauri/src/account.rs.
 */
export interface AccountView {
  name: string
  /** Whether the token may read gated repositories. */
  readsGated: boolean
}

/** The pages of Hugging Face about the user's tokens. Mirrors `TokenPagesView`. */
export interface TokenPages {
  /** Makes a token that can only read. */
  create: string
  /** Lists the user's tokens, to revoke one or change what it may do. */
  manage: string
}

/** One page of a search. Mirrors `SearchPageView`. */
export interface SearchPage {
  models: RemoteModelView[]
  /** What to send to get the next page; null on the last one. */
  next: string | null
}

/** Whether a file is likely to fit in memory. Mirrors `MemoryFitView`. */
export type MemoryFit = 'fits' | 'tight' | 'too_large'

/** The checksum a file's content must have. Mirrors `ChecksumView`. */
export interface Checksum {
  /** SHA-256 for the large files, the Git blob id for the small ones. */
  kind: 'sha256' | 'git_blob_sha1'
  hex: string
}

/** One file of a model, as the catalogue gave it. Mirrors `PackageFileView`. */
export interface PackageFile {
  /** Its path in the repository. */
  name: string
  sizeBytes: number
  checksum: Checksum
}

/**
 * One model of a repository: a GGUF file, or a safetensors model and the
 * files it is made of. Mirrors `FileChoiceView`.
 */
export interface FileChoice {
  /** The path of its main file in the repository; names the choice in the other commands. */
  name: string
  format: ModelFormat
  /** The size of all its files. */
  sizeBytes: number
  /** Its quantization as a GGUF file's name says ("Q4_K_M"), if it says one. */
  quantization: string | null
  /** How much of the model's precision its weights keep, as its name says; null when it does not. */
  quality: Quality | null
  /** Whether LibrIA can run it, as far as the catalogue tells. */
  verdict: Verdict
  /** Whether its header may tell more, and is to be read before a download. */
  worthChecking: boolean
  /** Null when the system did not say how much memory it has. */
  memoryFit: MemoryFit | null
  /** The memory it likely needs once loaded. */
  memoryNeeded: number
  /** The bytes of its files earlier downloads left on disk. */
  partialBytes: number
  /** Its files, the main one first, sent back to download it. */
  files: PackageFile[]
}

/**
 * Which model of a repository to choose: the one named; none, as the
 * smallest would want `wantedMemory` bytes free to leave the other programs
 * their share; or nothing can be said. Mirrors `SuggestionView`.
 */
export type Suggestion =
  | { kind: 'model'; name: string }
  | { kind: 'none_fits'; wantedMemory: number }
  | { kind: 'not_known' }

/** The models of a repository. Mirrors `RepositoryFilesView`. */
export interface RepositoryFiles {
  /** The memory the computer had to spare, which the hints are for. */
  availableMemory: number | null
  /** Smallest first. */
  files: FileChoice[]
  suggestion: Suggestion
  /** What looks like a model and cannot be downloaded as one, smallest first. */
  setAside: SetAsideFile[]
}

/**
 * A file of a repository that looks like a model and that LibrIA cannot
 * download as one: a companion file, a split model, an incomplete one.
 * Mirrors `SetAsideView`.
 */
export interface SetAsideFile {
  /** The path of the file, or of the first of them, in the repository. */
  name: string
  format: ModelFormat
  sizeBytes: number
  reason: Reason
}

/**
 * Where a download stands: `refused` when its first bytes showed a model
 * LibrIA cannot run, so that it stopped for good. Mirrors
 * `DownloadStateView`.
 */
export type DownloadState = 'queued' | 'downloading' | 'paused' | 'failed' | 'refused'

/** Why a download failed. Mirrors `FailureView`. */
export interface DownloadFailure {
  code: ErrorCode
  /** For too little disk space: the bytes still to download. */
  neededBytes: number | null
  /** For too little disk space: the bytes free on the disk. */
  availableBytes: number | null
  /** For too many requests: how long Hugging Face asked to wait, if it said. */
  retryAfterSeconds: number | null
}

/** A download not ended yet. Mirrors `DownloadView`. */
export interface DownloadView {
  repository: string
  /** The path of the model's main file in the repository: names the download. */
  file: string
  format: ModelFormat
  /** How many files the model is made of. */
  fileCount: number
  /** The size of all its files. */
  sizeBytes: number
  /** The bytes on disk so far. */
  downloadedBytes: number
  /** The licence the user accepted, if the repository declared one. */
  licence: string | null
  state: DownloadState
  /** Why it stopped, when it failed. */
  failure: DownloadFailure | null
  /** Why its model cannot be run, when it was refused. */
  refusal: Reason | null
}

/** A model to download, as the catalogue gave it. Mirrors `DownloadRequestView`. */
export interface DownloadRequest {
  repository: string
  format: ModelFormat
  /** Its files, the main one first. */
  files: PackageFile[]
  /** The licence the repository declared, which the user accepted. */
  licence: string | null
}

/** Who wrote a message. Mirrors `RoleView`. */
export type Role = 'system' | 'user' | 'assistant'

/** One message of the conversation. Mirrors `MessageView`. */
export interface MessageView {
  role: Role
  /** Empty for a reply cut while the model still thought. */
  text: string
  /** What the model thought before it answered, if it did. */
  reasoning: string | null
  /** Why the model did not finish this reply, if it did not. */
  interruption: Interruption | null
}

/**
 * Why a reply ended before the model had finished it: the user stopped it
 * (or something failed), it had as many tokens as a reply may have, or the
 * conversation filled the model's context window. Mirrors
 * `InterruptionView`.
 */
export type Interruption =
  | { kind: 'stopped' }
  | { kind: 'max_tokens'; tokens: number }
  | { kind: 'full_context'; tokens: number }

/** A part of a reply: what the model thinks, or what it answers. Mirrors `ReplyPartView`. */
export type ReplyPart = 'reasoning' | 'answer'

/** A piece of the reply being written. Mirrors `ChunkView`. */
export interface ReplyChunk {
  part: ReplyPart
  text: string
}

/** What can be asked of the thinking of the model loaded. Mirrors `ThinkingControlsView`. */
export interface ThinkingControls {
  /** Whether it can be told not to think. */
  canBeTurnedOff: boolean
  /** Whether it can be asked to stop thinking and answer. */
  canBeEnded: boolean
  /** The levels of effort it knows, the easiest first. */
  efforts: ReasoningEffort[]
  /** How long it can be let to think, the shortest first. */
  limits: ReasoningLimitChoice[]
}

/** How hard a model thinks before it answers. Mirrors `ReasoningEffortView`. */
export type ReasoningEffort = 'low' | 'medium' | 'high'

/** How long a model may think before it must answer. Mirrors `ReasoningLimitView`. */
export type ReasoningLimit = 'short' | 'medium' | 'long'

/** One length of reasoning to choose, and the most tokens it is. Mirrors `ReasoningLimitChoiceView`. */
export interface ReasoningLimitChoice {
  limit: ReasoningLimit
  tokens: number
}

/** How the model thinks in a conversation: the user's choice. Mirrors `ThinkingChoiceView`. */
export interface ThinkingChoice {
  /** Whether it thinks before it answers. */
  enabled: boolean
  effort: ReasoningEffort
  limit: ReasoningLimit
}

/** What a new conversation starts with. Mirrors `ThinkingChoice::default` of the domain. */
export const USUAL_THINKING: ThinkingChoice = { enabled: true, effort: 'low', limit: 'medium' }

/** A model just loaded: what can be asked of it, and what it runs with. Mirrors `LoadedModelView`. */
export interface LoadedModel {
  thinking: ThinkingControls
  /** Null when the engine does not say. */
  settings: ModelSettings | null
}

/** What a loaded model runs with. Mirrors `ModelSettingsView`. */
export interface ModelSettings {
  /** The context window opened for it, in tokens. */
  contextTokens: number
  /** The longest conversation it was trained to read, when it says. */
  trainedTokens: number | null
  /** The longest reply it may write, its reasoning included. */
  replyTokens: number
  /** How it picks its words, in the order to show it. */
  sampling: SamplingValue[]
}

/** The value of one sampling setting, and who chose it. Mirrors `SamplingValueView`. */
export interface SamplingValue {
  setting: SamplingSetting
  value: number
  source: SettingSource
}

/** A sampling setting. Mirrors `SamplingSettingView`. */
export type SamplingSetting = 'temperature' | 'top_k' | 'top_p' | 'min_p'

/**
 * Who chose the value of a setting: the user, the model's publisher in its
 * files, or no one (the engine's usual value). Mirrors `SettingSourceView`.
 */
export type SettingSource = 'user' | 'model' | 'default'

/** How much of the model's window a conversation takes. Mirrors `ContextUseView`. */
export interface ContextUse {
  conversationId: string
  /** What the model reads of it for its next reply. */
  tokens: number
  /** The size of the window. */
  window: number
  /** Whether to warn the user: the next reply may be cut. */
  nearlyFull: boolean
}

/**
 * Where a conversation stands with the model: no reply asked for, a reply
 * waiting behind other conversations, or a reply being written. Mirrors
 * `GenerationStateView`.
 */
export type GenerationState = 'idle' | 'queued' | 'generating'

/** A conversation as stored. Mirrors `ConversationView`. */
export interface ConversationView {
  /** Names the conversation in the other commands. */
  id: string
  /** Null until it has one. */
  title: string | null
  state: GenerationState
  /** How the model thinks before its next replies here. */
  thinking: ThinkingChoice
  messages: MessageView[]
}

/** One line of the list of conversations. Mirrors `ConversationSummaryView`. */
export interface ConversationSummary {
  id: string
  title: string | null
  /** When it last changed, in milliseconds since the Unix epoch. */
  updatedAt: number
  state: GenerationState
}

/**
 * What could not be opened when the app started: the folder that holds
 * the conversations, or their database file.
 */
export type StartupProblemKind = 'data_folder' | 'database'

/**
 * Why the app opened without its conversations. Mirrors
 * `StartupProblemView` in src-tauri/src/views.rs.
 */
export interface StartupProblem {
  problem: StartupProblemKind
  /** The folder or file concerned, for the user to find it. */
  path: string
}

/** A conversation that changed state. Mirrors `StateChangeView`. */
export interface GenerationStateChange {
  conversationId: string
  state: GenerationState
}

function isErrorCode(value: unknown): value is ErrorCode {
  return ERROR_CODES.some((code) => code === value)
}

/**
 * The code a failed command rejected with: alone, or as the `code` of a
 * failure that says more, as those of a model do. Anything else (an IPC
 * failure, a bug) is logged and reported as `internal`.
 */
export function errorCode(rejection: unknown): ErrorCode {
  const code =
    typeof rejection === 'object' && rejection !== null && 'code' in rejection
      ? rejection.code
      : rejection
  if (isErrorCode(code)) {
    return code
  }
  console.error('unexpected command failure', rejection)
  return 'internal'
}

/** The failure a command rejected with: a code alone says nothing more. */
export function failureOf(rejection: unknown): Failure {
  const { name, neededBytes, availableBytes, details } = told<Failure>(rejection)
  return {
    code: errorCode(rejection),
    name: name ?? null,
    neededBytes: neededBytes ?? null,
    availableBytes: availableBytes ?? null,
    details: details ?? null,
  }
}

/** The same for `loadModel`: unless the worker says so, no model is kept. */
export function loadFailureOf(rejection: unknown): LoadFailure {
  return {
    ...failureOf(rejection),
    modelKept: told<LoadFailure>(rejection).modelKept ?? false,
  }
}

/** The fields of a rejection that comes from the worker; none for any other. */
function told<T extends Failure>(rejection: unknown): Partial<T> {
  const fromWorker =
    typeof rejection === 'object' &&
    rejection !== null &&
    'code' in rejection &&
    isErrorCode(rejection.code)
  return fromWorker ? (rejection as Partial<T>) : {}
}

/** Why the app opened without its conversations, or null when it has them. */
export function startupProblem(): Promise<StartupProblem | null> {
  return invoke('startup_problem')
}

/**
 * Adds the GGUF file, or the safetensors model's folder, at `path` to the
 * library where it is, without copying it; resolves with its entry, or
 * rejects with a `Failure`.
 */
export function importModel(path: string): Promise<LocalModelView> {
  return invoke('import_model', { path })
}

/**
 * Loads the model of the library at `path`; resolves once it is loaded,
 * with what can be asked of its thinking and what it runs with, or rejects
 * with a `LoadFailure`.
 */
export function loadModel(path: string): Promise<LoadedModel> {
  return invoke('load_model', { path })
}

/** Every model of the library, in the order they were added. */
export function listModels(): Promise<LocalModelView[]> {
  return invoke('list_models')
}

/**
 * Takes the model at `path` out of the library, deleting its files when it
 * was downloaded; refused with `model_loaded` for the model in use.
 */
export function removeModel(path: string): Promise<void> {
  return invoke('remove_model', { path })
}

/**
 * One page of the catalogue's repositories whose name contains `text` and
 * that offer a model in `format` (in either when null), the most
 * downloaded first; `after` is the previous page's `next`.
 */
export function searchModels(
  text: string,
  format: ModelFormat | null,
  after: string | null,
): Promise<SearchPage> {
  return invoke('search_models', { text, format, after })
}

/** The files of `repository`, smallest first, with whether LibrIA can run each. */
export function listModelFiles(repository: string): Promise<RepositoryFiles> {
  return invoke('list_model_files', { repository })
}

/**
 * The few GGUF versions of the model of `repository` that LibrIA may run, the
 * most downloaded first, by what their publishers say; none when there is none.
 */
export function ggufVersions(repository: string): Promise<RemoteModelView[]> {
  return invoke('gguf_versions', { repository })
}

/**
 * What the first bytes of `file`, read on Hugging Face, tell of it, or null
 * when they tell nothing: for the one the user is about to download, when
 * it is worth checking.
 */
export function checkModelFile(file: DownloadRequest): Promise<CheckedFile | null> {
  return invoke('check_model_file', { file })
}

/** The address of the page of `repository` on Hugging Face, where its terms are accepted. */
export function repositoryPage(repository: string): Promise<string> {
  return invoke('repository_page', { repository })
}

/**
 * The user's account on Hugging Face, as it was when last checked, or null
 * when they gave no token. Goes nowhere online, but the system's keychain
 * may ask to be unlocked.
 */
export function account(): Promise<AccountView | null> {
  return invoke('account')
}

/** The addresses where the user makes and revokes tokens. */
export function tokenPages(): Promise<TokenPages> {
  return invoke('token_pages')
}

/**
 * Keeps `token` in the system's keychain once Hugging Face said whose it
 * is; resolves with that account.
 */
export function saveToken(token: string): Promise<AccountView> {
  return invoke('save_token', { token })
}

/**
 * Asks Hugging Face whether it still accepts the token kept; resolves with
 * its account as it is now, or null when there is no token.
 */
export function checkToken(): Promise<AccountView | null> {
  return invoke('check_token')
}

/** Deletes the token from the system's keychain; Hugging Face still accepts it. */
export function deleteToken(): Promise<void> {
  return invoke('delete_token')
}

/** Every download not ended yet, in the order asked. */
export function listDownloads(): Promise<DownloadView[]> {
  return invoke('list_downloads')
}

/**
 * Queues the download of `file`, whose licence the user accepted, or
 * resumes it. Resolves at once: `onDownloadsChange` tells how it goes.
 */
export function startDownload(file: DownloadRequest): Promise<void> {
  return invoke('start_download', { file })
}

/** Pauses the download of `file` in `repository`, keeping what arrived. */
export function pauseDownload(repository: string, file: string): Promise<void> {
  return invoke('pause_download', { repository, file })
}

/** Queues the paused or failed download of `file` in `repository` again. */
export function resumeDownload(repository: string, file: string): Promise<void> {
  return invoke('resume_download', { repository, file })
}

/** Cancels the download of `file` in `repository` and deletes what arrived. */
export function cancelDownload(repository: string, file: string): Promise<void> {
  return invoke('cancel_download', { repository, file })
}

/** Starts a new, empty conversation, where the model thinks before it answers as `thinking` says. */
export function createConversation(thinking: ThinkingChoice): Promise<ConversationView> {
  return invoke('create_conversation', { thinking })
}

/** Every conversation, the most recently updated first. */
export function listConversations(): Promise<ConversationSummary[]> {
  return invoke('list_conversations')
}

/** The conversation as stored, answered at once even during a reply. */
export function openConversation(conversationId: string): Promise<ConversationView> {
  return invoke('open_conversation', { conversationId })
}

/** Gives the conversation the title the user chose. */
export function renameConversation(conversationId: string, title: string): Promise<void> {
  return invoke('rename_conversation', { conversationId, title })
}

/** Deletes the conversation for good, withdrawing or stopping its reply. */
export function deleteConversation(conversationId: string): Promise<void> {
  return invoke('delete_conversation', { conversationId })
}

/**
 * Sends `text` in the conversation and calls `onChunk` with each piece of
 * the reply, in order. The reply may wait behind other conversations
 * first. Resolves once the reply has ended (finished, stopped, cut or
 * failed), or once it was withdrawn before starting.
 */
export function sendMessage(
  conversationId: string,
  text: string,
  onChunk: (chunk: ReplyChunk) => void,
): Promise<void> {
  return invoke('send_message', { conversationId, text, onChunk: new Channel<ReplyChunk>(onChunk) })
}

/**
 * Has the model go on with the conversation's last reply, which its length
 * had cut, and calls `onChunk` with each piece of the rest, as
 * `sendMessage` does.
 */
export function continueReply(
  conversationId: string,
  onChunk: (chunk: ReplyChunk) => void,
): Promise<void> {
  return invoke('continue_reply', { conversationId, onChunk: new Channel<ReplyChunk>(onChunk) })
}

/**
 * Asks the model again for the answer the conversation's last message did
 * not get, and calls `onChunk` with each piece of it, as `sendMessage` does.
 */
export function retryReply(
  conversationId: string,
  onChunk: (chunk: ReplyChunk) => void,
): Promise<void> {
  return invoke('retry_reply', { conversationId, onChunk: new Channel<ReplyChunk>(onChunk) })
}

/** Asks the conversation's reply being written to end its reasoning and answer. */
export function endReasoning(conversationId: string): Promise<void> {
  return invoke('end_reasoning', { conversationId })
}

/** Changes how the model thinks before its next replies in the conversation. */
export function setThinking(conversationId: string, thinking: ThinkingChoice): Promise<void> {
  return invoke('set_thinking', { conversationId, thinking })
}

/**
 * Withdraws the conversation's waiting reply, or asks the one being
 * written to stop; its text so far is kept.
 */
export function stopGeneration(conversationId: string): Promise<void> {
  return invoke('stop_generation', { conversationId })
}

/**
 * Calls `handler` each time a conversation changes state. Resolves with
 * the function that stops listening. The event's name mirrors
 * `GENERATION_STATE_EVENT` in src-tauri/src/views.rs.
 */
export function onGenerationStateChange(
  handler: (change: GenerationStateChange) => void,
): Promise<UnlistenFn> {
  return listen<GenerationStateChange>('generation-state', (event) => handler(event.payload))
}

/**
 * Calls `handler` with how much of the model's window a conversation takes,
 * before each reply and after it. Resolves with the function that stops
 * listening. The event's name mirrors `CONTEXT_USE_EVENT` in views.rs.
 */
export function onContextUse(handler: (used: ContextUse) => void): Promise<UnlistenFn> {
  return listen<ContextUse>('context-use', (event) => handler(event.payload))
}

/**
 * Calls `handler` with every download not ended yet, each time one starts,
 * moves on, stops or ends. Resolves with the function that stops
 * listening. The event's name mirrors `DOWNLOADS_EVENT` in views.rs.
 */
export function onDownloadsChange(
  handler: (downloads: DownloadView[]) => void,
): Promise<UnlistenFn> {
  return listen<DownloadView[]>('downloads', (event) => handler(event.payload))
}

/**
 * Calls `handler` each time a download adds a model to the library.
 * Resolves with the function that stops listening. The event's name
 * mirrors `LIBRARY_EVENT` in views.rs.
 */
export function onLibraryChange(handler: () => void): Promise<UnlistenFn> {
  return listen('library', () => handler())
}

/** Asks the user for a GGUF file with the system's file dialog. */
function chooseModelFile(): Promise<string | null> {
  return open({
    multiple: false,
    directory: false,
    filters: [{ name: i18n.m.model.fileFilter, extensions: ['gguf'] }],
  })
}

/** Asks the user for a safetensors model's folder with the system's folder dialog. */
function chooseModelFolder(): Promise<string | null> {
  return open({ multiple: false, directory: true })
}

/**
 * The real Backend: LibrIA's commands, the dialog and opener plugins, and
 * the webview's clipboard. Not unit-tested: it only forwards to Tauri.
 */
export const tauriBackend: Backend = {
  startupProblem,
  chooseModelFile,
  chooseModelFolder,
  importModel,
  loadModel,
  listModels,
  removeModel,
  searchModels,
  listModelFiles,
  ggufVersions,
  checkModelFile,
  repositoryPage,
  account,
  tokenPages,
  saveToken,
  checkToken,
  deleteToken,
  listDownloads,
  startDownload,
  pauseDownload,
  resumeDownload,
  cancelDownload,
  onDownloadsChange,
  onLibraryChange,
  createConversation,
  listConversations,
  renameConversation,
  deleteConversation,
  sendMessage,
  continueReply,
  retryReply,
  endReasoning,
  setThinking,
  stopGeneration,
  openConversation,
  onGenerationStateChange,
  onContextUse,
  // The opener plugin only lets http and https through
  // (src-tauri/capabilities/default.json).
  openLink: (url) => openUrl(url),
  copyText: (text) => navigator.clipboard.writeText(text),
}
