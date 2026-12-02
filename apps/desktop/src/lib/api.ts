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

/** A model file of the library. Mirrors `LocalModelView`. */
export interface LocalModelView {
  /** Where its file is; names the model in `loadModel`. */
  path: string
  /** The name of its file, to show. */
  name: string
}

/** Who wrote a message. Mirrors `RoleView`. */
export type Role = 'system' | 'user' | 'assistant'

/** One message of the conversation. Mirrors `MessageView`. */
export interface MessageView {
  role: Role
  text: string
  /** Whether the model was stopped before finishing this reply. */
  interrupted: boolean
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
 * The code a failed command rejected with. Anything else (an IPC failure,
 * a bug) is logged and reported as `internal`.
 */
export function errorCode(rejection: unknown): ErrorCode {
  if (isErrorCode(rejection)) {
    return rejection
  }
  console.error('unexpected command failure', rejection)
  return 'internal'
}

/** Why the app opened without its conversations, or null when it has them. */
export function startupProblem(): Promise<StartupProblem | null> {
  return invoke('startup_problem')
}

/**
 * Adds the GGUF file at `path` to the library where it is, without copying
 * it; resolves with its entry.
 */
export function importModel(path: string): Promise<LocalModelView> {
  return invoke('import_model', { path })
}

/** Loads the model of the library at `path`; resolves once it is loaded. */
export function loadModel(path: string): Promise<void> {
  return invoke('load_model', { path })
}

/** Starts a new, empty conversation. */
export function createConversation(): Promise<ConversationView> {
  return invoke('create_conversation')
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
 * first. Resolves once the reply has ended (finished, stopped or failed),
 * or once it was withdrawn before starting.
 */
export function sendMessage(
  conversationId: string,
  text: string,
  onChunk: (chunk: string) => void,
): Promise<void> {
  return invoke('send_message', { conversationId, text, onChunk: new Channel<string>(onChunk) })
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

/** Asks the user for a GGUF file with the system's file dialog. */
function chooseModelFile(): Promise<string | null> {
  return open({
    multiple: false,
    directory: false,
    filters: [{ name: i18n.m.model.fileFilter, extensions: ['gguf'] }],
  })
}

/**
 * The real Backend: LibrIA's commands, the dialog and opener plugins, and
 * the webview's clipboard. Not unit-tested: it only forwards to Tauri.
 */
export const tauriBackend: Backend = {
  startupProblem,
  chooseModelFile,
  importModel,
  loadModel,
  createConversation,
  listConversations,
  renameConversation,
  deleteConversation,
  sendMessage,
  stopGeneration,
  openConversation,
  onGenerationStateChange,
  // The opener plugin only lets http and https through
  // (src-tauri/capabilities/default.json).
  openLink: (url) => openUrl(url),
  copyText: (text) => navigator.clipboard.writeText(text),
}
