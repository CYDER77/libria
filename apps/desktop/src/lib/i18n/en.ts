import type { ErrorCode, StartupProblemKind } from '../api'

/**
 * Every user-visible text of the UI, in English. This object is the
 * reference: its shape is the `Messages` type that every other language
 * must match, so a missing or extra text fails the type check. Texts with
 * a variable part are functions.
 */
export const en = {
  app: {
    name: 'LibrIA',
  },
  language: {
    label: 'Language',
  },
  model: {
    choose: 'Choose a .gguf file…',
    change: 'Change model',
    fileFilter: 'GGUF models',
    emptyTitle: 'Choose a model to begin',
    emptyBody:
      'LibrIA runs entirely on your computer. Pick a chat (instruct) model in GGUF format.',
    loading: (file: string) => `Loading ${file}…`,
    ready: 'The model is ready. Write your first message.',
    none: 'No model loaded',
  },
  chat: {
    conversation: 'Conversation',
    you: 'You',
    assistant: 'LibrIA',
    writing: 'LibrIA is writing…',
    waiting: 'Waiting for the model…',
    interrupted: 'Stopped before the end',
    message: 'Message',
    placeholder: 'Write a message…',
    placeholderNoModel: 'Choose a model to start writing',
    hint: 'Enter to send · Shift+Enter for a new line',
    hintGenerating: 'Escape to stop',
    send: 'Send',
    stop: 'Stop',
  },
  conversations: {
    list: 'Conversations',
    new: 'New conversation',
    /** The tooltip of the New conversation button, with its shortcut. */
    newWithShortcut: (keys: string) => `New conversation (${keys})`,
    shortcut: 'Ctrl+N',
    shortcutApple: '⌘N',
    untitled: 'New conversation',
    none: 'No conversations yet.',
    today: 'Today',
    yesterday: 'Yesterday',
    earlier: 'Earlier',
    queued: 'Waiting',
    generating: 'Writing…',
    rename: (title: string) => `Rename “${title}”`,
    titleField: 'Title',
    delete: (title: string) => `Delete “${title}”`,
    deleteQuestion: 'Delete this conversation?',
    deleteForGood: (title: string) => `“${title}” will be deleted for good.`,
    deleteStopsReply: 'Its reply in progress will be stopped.',
    confirmDelete: 'Delete',
    cancel: 'Cancel',
  },
  startup: {
    title: 'LibrIA cannot open its conversations',
    problems: {
      data_folder: {
        what: 'The folder that should hold them cannot be created:',
        remedy: 'Check that you are allowed to write there, then restart LibrIA.',
      },
      database: {
        what: 'The file that holds them cannot be opened:',
        remedy:
          'It may be damaged, or written by a newer version of LibrIA. To start again with no conversation, close LibrIA and move this file elsewhere, with the files beside it whose names end in -wal and -shm.',
      },
    } satisfies Record<StartupProblemKind, { what: string; remedy: string }>,
    details: 'The details are in the log, in the terminal LibrIA was started from.',
  },
  code: {
    copy: 'Copy',
    copied: 'Copied',
    copyFailed: 'Could not copy',
  },
  common: {
    dismiss: 'Dismiss',
  },
  errors: {
    empty_message: 'Write something before sending.',
    invalid_model_path: 'This path does not point to a model file.',
    model_not_found: 'The model file cannot be found or read.',
    unsupported_format: 'This file is not a GGUF model.',
    no_model_loaded: 'Choose a model first.',
    context_too_long: 'The conversation is too long for this model.',
    missing_chat_template:
      'This model has no chat template. It is probably a base model: pick a chat (instruct) model.',
    unsupported_chat_template: 'The chat template of this model is not supported.',
    empty_reply: 'The model replied with no text.',
    busy: 'Wait for the current task to finish.',
    model_in_use: 'Stop or wait for the replies in progress before changing the model.',
    conversation_not_found: 'This conversation no longer exists.',
    storage_failure: 'The conversations could not be saved or read. See the logs for details.',
    model_not_in_library: 'This model is not in the library. Choose its file again.',
    library_failure: 'The model library could not be saved or read. See the logs for details.',
    empty_title: 'Give the conversation a title.',
    title_too_long: 'This title is too long.',
    engine_failure: 'The inference engine failed. See the logs for details.',
    engine_stopped: 'The inference engine has stopped. Restart LibrIA.',
    internal: 'Something unexpected went wrong.',
  } satisfies Record<ErrorCode, string>,
}

/** The shape every language's texts must have. */
export type Messages = typeof en
