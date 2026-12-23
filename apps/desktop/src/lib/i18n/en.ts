import type { ErrorCode, MemoryFit, ModelFormat, StartupProblemKind } from '../api'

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
    choose: 'Choose a model…',
    change: 'Change model',
    fileFilter: 'GGUF models',
    emptyTitle: 'Choose a model to begin',
    emptyBody:
      'LibrIA runs entirely on your computer. Download a chat (instruct) model from Hugging Face, or use a GGUF file or a safetensors model you already have.',
    loading: (file: string) => `Loading ${file}…`,
    ready: 'The model is ready. Write your first message.',
    none: 'No model loaded',
  },
  models: {
    title: 'Models',
    open: 'Models',
    back: 'Back to conversations',
    mine: 'My models',
    discover: 'Discover',
    cancel: 'Cancel',
    formats: {
      gguf: 'GGUF',
      safetensors: 'Safetensors',
    } satisfies Record<ModelFormat, string>,
    fileCount: (count: number) => (count === 1 ? '1 file' : `${count} files`),
    // My models
    importFile: 'Import a GGUF file…',
    importFolder: 'Import a safetensors folder…',
    downloadsTitle: 'Downloads',
    onThisComputer: 'On this computer',
    noModels:
      'No model yet. Find one in Discover, or import a GGUF file or a safetensors model’s folder you already have.',
    downloadedFrom: (repository: string) => `Downloaded from ${repository}`,
    importedFrom: (folder: string) => `Imported from ${folder}`,
    licence: (licence: string) => `Licence: ${licence}`,
    noLicence: 'No licence declared',
    inUse: 'In use',
    missing: 'Not found',
    use: 'Use',
    useNamed: (name: string) => `Use ${name}`,
    remove: 'Remove',
    removeNamed: (name: string) => `Remove ${name}`,
    removeQuestion: (name: string) => `Remove ${name}?`,
    removeDeletes: (size: string) => `Its files will be deleted from your disk (${size} freed).`,
    removeForgets: 'Its files stay where they are; LibrIA only forgets them.',
    inUseCannotRemove: 'Load another model before removing this one.',
    // Downloads
    progress: (done: string, total: string) => `${done} of ${total}`,
    remaining: (duration: string) => `about ${duration} left`,
    queued: 'Waiting',
    paused: 'Paused',
    failed: 'Failed',
    pause: 'Pause',
    pauseNamed: (file: string) => `Pause ${file}`,
    resume: 'Resume',
    resumeNamed: (file: string) => `Resume ${file}`,
    resumeAt: (percent: string) => `Resume (${percent})`,
    retry: 'Retry',
    retryNamed: (file: string) => `Retry ${file}`,
    cancelNamed: (file: string) => `Cancel the download of ${file}`,
    indicator: (percent: string) => `Downloading: ${percent}`,
    indicatorFailed: 'A download failed',
    notEnoughSpace: (needed: string, available: string) =>
      `Not enough space on the disk: ${needed} must be free and ${available} are left. Free some space, or remove models you no longer use.`,
    rateLimitedFor: (wait: string) =>
      `Hugging Face is limiting requests for now. Try again in ${wait}.`,
    notEnoughMemory: (needed: string, available: string) =>
      `Not enough free memory to load this model: it needs at least ${needed} and ${available} are free. Close other programs, or choose a smaller model.`,
    missingFile: (name: string) =>
      `The file ${name} is missing from this model’s folder. Download the model again.`,
    unsupportedArchitecture: (name: string) =>
      `LibrIA cannot run this kind of model yet: its architecture (${name}) is not supported.`,
    unsupportedQuantization: (name: string) =>
      `LibrIA cannot read this model’s weights: their form (type ${name}) is not known to its engine. Choose another version of the model.`,
    loadFailed: 'The engine could not load this model. The technical details say what it met.',
    // Discover
    search: 'Search Hugging Face',
    searchPlaceholder: 'Model name: qwen, llama, mistral…',
    formatFilter: 'Format',
    allFormats: 'All formats',
    popular: 'Most downloaded',
    results: (text: string) => `Results for “${text}”`,
    noResults: (text: string) => `No model matches “${text}”.`,
    searching: 'Searching…',
    moreResults: 'More results',
    by: (author: string) => `by ${author}`,
    downloads: (count: string) => `${count} downloads`,
    gated: 'Restricted access',
    gatedHint: 'Its publisher asks users to accept terms on Hugging Face first.',
    architecture: (architecture: string) => `Architecture: ${architecture}`,
    architectureUnsupported: (architecture: string) => `${architecture}: not supported yet`,
    architectureUnsupportedHint: {
      gguf: 'The llama.cpp built into this version of LibrIA does not know this architecture: a later version may.',
      safetensors: 'This version of LibrIA cannot run this architecture in the safetensors format.',
    } satisfies Record<ModelFormat, string>,
    notChat: (architecture: string) => `${architecture}: not a chat model`,
    notChatHint:
      'LibrIA knows this kind of model but cannot chat with it: it is made for something else, such as search, speech, images or helping another model.',
    tryAgain: 'Try again',
    // A repository
    backToResults: 'Results',
    viewOnHub: 'View on Hugging Face',
    memoryHint: (memory: string) => `Hints for the ${memory} of free memory`,
    memoryUnknown: 'The free memory is unknown, so there is no hint.',
    readingFiles: 'Reading the files…',
    noFiles: 'This repository has no model LibrIA can download.',
    unquantized: 'Unquantized',
    unquantizedHint: 'Its weights are kept at 16 or 32 bits each: the largest form of the model.',
    safetensorsSlower:
      'A safetensors model runs about four times slower than the same model as a quantized GGUF file, and takes more memory.',
    tooLargeUnquantized: (needed: string, available: string) =>
      `Unquantized, this model needs about ${needed} of memory, and ${available} are free: it will most likely not load. Look for a quantized GGUF version of it, which is much smaller.`,
    architectureWarning: {
      gguf: (architecture: string) =>
        `This version of LibrIA does not know the ${architecture} architecture: the GGUF file would download but not load.`,
      safetensors: (architecture: string) =>
        `This version of LibrIA cannot run the ${architecture} architecture in the safetensors format: the model would download but not load.`,
    } satisfies Record<ModelFormat, (architecture: string) => string>,
    notChatWarning: (architecture: string) =>
      `A model of the ${architecture} architecture is not a chat model: LibrIA could not chat with it.`,
    fit: {
      fits: 'Fits in memory',
      tight: 'Tight',
      too_large: 'Too large',
    } satisfies Record<MemoryFit, string>,
    fitHint: {
      fits: 'The model and its working memory fit in the free memory.',
      tight: 'The model fits with little room left: it may be slow, and other apps may suffer.',
      too_large: 'The model is larger than the free memory: it would not load, or very slowly.',
    } satisfies Record<MemoryFit, string>,
    download: 'Download',
    downloadNamed: (file: string) => `Download ${file}`,
    inLibrary: 'In my models',
    // Before a download
    licenceQuestion: (file: string) => `Download ${file}?`,
    licenceIs: (licence: string) => `Licence: ${licence}`,
    readLicence: 'Read the licence on the model page',
    noLicenceDeclared:
      'This repository declares no licence: read its page before using the model.',
    readPage: 'Read the model page',
    notCovered:
      'LibrIA’s licence does not cover models: each has its own, set by its publisher, and it is up to you to respect it.',
    gatedWarning:
      'Restricted access: its publisher asks users to accept terms on Hugging Face, and LibrIA cannot use a Hugging Face account yet. The download will probably be refused.',
    accept: (licence: string) => `I have read the licence ${licence} and agree to respect it.`,
    acceptNoLicence: 'I have read the model page and agree to respect its terms.',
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
    technicalDetails: 'Technical details',
  },
  errors: {
    empty_message: 'Write something before sending.',
    invalid_model_path: 'This path does not point to a model file.',
    model_not_found: 'The model’s file or folder cannot be found or read.',
    unsupported_format: 'This is neither a GGUF file nor the folder of a safetensors model.',
    incomplete_model:
      'This file holds only part of a model and cannot chat on its own. Choose the model’s main file.',
    companion_file:
      'This file goes with a model (a vision projector, for example) and cannot chat on its own. Choose the model’s main file.',
    damaged_file: 'The model’s file is damaged or incomplete. Download it again.',
    not_chat_model:
      'This model does not chat: it is of another kind, such as an embedding or a speech model. Choose a chat (instruct) model.',
    missing_model_file:
      'A file is missing from this model’s folder. Its name is in the logs: download the model again.',
    unsupported_architecture:
      'LibrIA cannot run this kind of model yet (its architecture is not supported).',
    unsupported_quantization:
      'LibrIA cannot read this model’s weights: they are in a form its engine does not know. Choose another version of the model.',
    not_enough_memory:
      'Not enough free memory to load this model. Close other programs, or choose a smaller model.',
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
    model_loaded: 'This model is in use. Load another one before removing it.',
    offline:
      'Cannot reach Hugging Face. Check your Internet connection. The models you already downloaded remain usable.',
    timed_out: 'Hugging Face is not answering. Try again in a moment.',
    rate_limited: 'Hugging Face is limiting requests for now. Try again in a moment.',
    repository_not_found: 'This repository (or this file) does not exist or is private.',
    remote_file_not_found: 'This repository (or this file) does not exist or is private.',
    access_denied:
      'This model has restricted access: its publisher asks users to accept terms on Hugging Face, and LibrIA cannot use a Hugging Face account yet. Look for another publication of this model.',
    catalogue_unavailable: 'Hugging Face did not answer as expected. See the logs for details.',
    network_failure:
      'The connection was cut. What arrived is kept: Retry continues where the download stopped.',
    download_storage_failure: 'The file could not be written to the disk. See the logs for details.',
    not_enough_disk_space:
      'Not enough space on the disk. Free some space, or remove models you no longer use.',
    checksum_mismatch:
      'The file received is damaged (its checksum does not match) and was deleted. Try again.',
    internal: 'Something unexpected went wrong.',
  } satisfies Record<ErrorCode, string>,
}

/** The shape every language's texts must have. */
export type Messages = typeof en
