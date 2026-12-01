// Typed wrappers around the Tauri commands of src-tauri/src/commands.rs.
// The types below mirror the Rust ones by hand: keep both sides in sync.

import { Channel, invoke } from '@tauri-apps/api/core'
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
  'engine_failure',
  'engine_stopped',
  'internal',
] as const

/** One of the stable codes a command rejects with. */
export type ErrorCode = (typeof ERROR_CODES)[number]

/** Who wrote a message. Mirrors `RoleView`. */
export type Role = 'system' | 'user' | 'assistant'

/** One message of the conversation. Mirrors `MessageView`. */
export interface MessageView {
  role: Role
  text: string
  /** Whether the model was stopped before finishing this reply. */
  interrupted: boolean
}

/** The conversation so far. Mirrors `ConversationView`. */
export interface ConversationView {
  messages: MessageView[]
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

/** Loads the GGUF model at `path`; resolves once it is loaded. */
export function loadModel(path: string): Promise<void> {
  return invoke('load_model', { path })
}

/**
 * Sends `text` and calls `onChunk` with each piece of the reply, in order.
 * Resolves once the reply has ended (finished, stopped or failed).
 */
export function sendMessage(text: string, onChunk: (chunk: string) => void): Promise<void> {
  return invoke('send_message', { text, onChunk: new Channel<string>(onChunk) })
}

/** Asks the reply in progress to stop; its text so far is kept. */
export function stopGeneration(): Promise<void> {
  return invoke('stop_generation')
}

/** The conversation so far; asked during a reply, resolves once it ends. */
export function getConversation(): Promise<ConversationView> {
  return invoke('get_conversation')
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
  chooseModelFile,
  loadModel,
  sendMessage,
  stopGeneration,
  getConversation,
  // The opener plugin only lets http and https through
  // (src-tauri/capabilities/default.json).
  openLink: (url) => openUrl(url),
  copyText: (text) => navigator.clipboard.writeText(text),
}
