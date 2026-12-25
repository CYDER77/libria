import type {
  ErrorCode,
  MemoryFit,
  ModelFormat,
  ModelWarning,
  Quality,
  ReasonCode,
  ReasoningEffort,
  ReasoningLimit,
  SamplingSetting,
  SettingSource,
  StartupProblemKind,
} from '../api'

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
    // What the model in use runs with
    runsWith: 'Settings of the model in use',
    contextWindow: 'Context window',
    tokens: (count: string) => `${count} tokens`,
    shortened: (trained: string) => `shortened to fit in memory: it can read ${trained}`,
    longestReply: 'Longest reply',
    settings: {
      temperature: 'Temperature',
      top_k: 'Top-k',
      top_p: 'Top-p',
      min_p: 'Min-p',
    } satisfies Record<SamplingSetting, string>,
    sources: {
      user: 'your choice',
      model: 'recommended by the model',
      default: 'usual value',
    } satisfies Record<SettingSource, string>,
    // Downloads
    progress: (done: string, total: string) => `${done} of ${total}`,
    remaining: (duration: string) => `about ${duration} left`,
    queued: 'Waiting',
    paused: 'Paused',
    failed: 'Failed',
    stopped: 'Stopped:',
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
    gatedToOpen:
      'Open it to know: LibrIA then asks Hugging Face whether your account has access to it.',
    openSettings: 'Open the settings',
    readTerms: 'Read the terms on the model page',
    architecture: (architecture: string) => `Architecture: ${architecture}`,
    notJudged: 'Not checked',
    notJudgedHint:
      'Hugging Face does not say enough to tell whether LibrIA can use it: LibrIA will check before or during the download.',
    reasonIn: (format: string, reason: string) => `${format}: ${reason}`,
    reasons: {
      companion_file: 'A file that goes with a model, not a model',
      incomplete_model: 'A file LibrIA must read is missing, or has an unusual name',
      missing_model_file: 'A file LibrIA must read is missing, or has an unusual name',
      damaged_file: 'Damaged file',
      not_chat_model: 'Not a chat model',
      unsupported_architecture: 'Architecture not supported',
      unsupported_quantization: 'Weights in a form LibrIA cannot read',
      missing_chat_template: 'No chat template: probably a base model',
      unsupported_chat_template: 'Chat template not supported',
      token_missing: 'Restricted access: LibrIA needs a token of your Hugging Face account',
      token_refused: 'Restricted access: Hugging Face refuses your token',
      terms_not_accepted: 'Restricted access: its terms are not accepted by your account',
      not_enough_memory: 'Too large for this computer',
    } satisfies Record<ReasonCode, string>,
    missingFileShort: (name: string) => `Incomplete model: ${name} is missing`,
    unsupportedArchitectureShort: (name: string) => `Architecture ${name} not supported`,
    unsupportedQuantizationShort: (name: string) =>
      `Weights in a form LibrIA cannot read (type ${name})`,
    tooLargeForComputer: (needed: string, total: string) =>
      `Too large for this computer: it needs at least ${needed} of memory, and there is ${total} in all`,
    // The memory to spare has its own badge (`fit`).
    warnings: {
      very_coarse_quantization:
        'Less than 2 bits per weight: it may answer nonsense, or nothing at all.',
      coarse_quantization: 'About 2 bits per weight: it may answer poorly.',
      reasoning_model: 'Reasoning model: it thinks before it answers.',
    } satisfies Record<Exclude<ModelWarning, 'tight_memory'>, string>,
    tryAgain: 'Try again',
    // A repository
    backToResults: 'Results',
    viewOnHub: 'View on Hugging Face',
    memoryHint: (memory: string) => `Hints for the ${memory} of free memory`,
    memoryUnknown: 'The free memory is unknown, so there is no hint.',
    readingFiles: 'Reading the files…',
    noFiles: 'This repository has no model LibrIA can download.',
    // How much of the model a file keeps
    quality: {
      very_coarse: 'Extremely compressed',
      coarse: 'Heavily compressed',
      balanced: 'Balanced',
      fine: 'Precise',
      unquantized: 'Unquantized',
    } satisfies Record<Quality, string>,
    qualityHint: {
      very_coarse: 'Less than 2 bits per weight: the smallest files, and the worst answers.',
      coarse: 'About 2 bits per weight: a small file, whose answers may suffer.',
      balanced: 'About 3 or 4 bits per weight: a good balance between size and answers.',
      fine: '5 bits per weight or more: answers close to those of the original model.',
      unquantized: 'Its weights are kept at 16 or 32 bits each: the largest form of the model.',
    } satisfies Record<Quality, string>,
    suggested: 'Suggested',
    suggestedHint:
      'The most precise of those that fit in the free memory with room for a long conversation, leaving some to other programs.',
    noneFits: (wanted: string, available: string) =>
      `No file fits comfortably: the smallest needs ${wanted} of free memory, and there is ${available}. Close some programs, or choose a smaller model.`,
    safetensorsSlower:
      'A safetensors model runs about four times slower than the same model as a quantized GGUF file, and takes more memory.',
    tooLargeUnquantized: (needed: string, available: string) =>
      `Unquantized, this model needs about ${needed} of memory, and ${available} are free: it will most likely not load. Look for a quantized GGUF version of it, which is much smaller.`,
    noUsableFiles: 'LibrIA can use no model of this repository.',
    // The GGUF versions of a safetensors model
    ggufVersions: 'Use a GGUF version',
    ggufVersionsHint:
      'Compressed versions of this model, by what their publishers say: smaller, and faster in LibrIA. The most downloaded first.',
    lookingForVersions: 'Looking for GGUF versions…',
    noGgufVersion: 'No GGUF version of this model was found that LibrIA can use.',
    unusableFiles: (count: number) =>
      count === 1 ? 'LibrIA cannot use this file (1)' : `LibrIA cannot use these files (${count})`,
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
    checkingFile: 'Checking the file…',
    cannotUse: (file: string) => `LibrIA cannot use ${file}`,
    notJudgedExplanation: {
      gguf: 'Nothing tells yet whether LibrIA can use this file. It will check the first megabytes, and stop the download if the file cannot be used.',
      safetensors:
        'Hugging Face does not say enough to tell whether LibrIA can use this model: you will know when you load it.',
    } satisfies Record<ModelFormat, string>,
    accept: (licence: string) => `I have read the licence ${licence} and agree to respect it.`,
    acceptNoLicence: 'I have read the model page and agree to respect its terms.',
  },
  settings: {
    title: 'Settings',
    open: 'Settings',
    backToModels: 'Back to models',
    // The Hugging Face account
    account: 'Hugging Face account',
    accountIntro:
      'Some models (Llama, Gemma…) ask users to accept their terms on Hugging Face. With a token of your account, LibrIA can download those whose terms you accepted.',
    readingAccount: 'Reading the keychain…',
    token: 'Token',
    checkAndSave: 'Check and save',
    readOnly: 'A read-only token is enough.',
    createToken: 'Create a token on Hugging Face',
    kept: 'The token is kept in your system’s keychain, and sent only to Hugging Face, only for models with restricted access.',
    refusedOnSave:
      'Hugging Face refuses this token. Check that you copied it whole, or create another one.',
    notSaved: 'The token was not saved.',
    connectedAs: 'Connected as',
    checkAgain: 'Check again',
    checking: 'Asking Hugging Face…',
    accepted: 'Hugging Face accepts this token.',
    refusedSince: (name: string) =>
      `Hugging Face no longer accepts the token of ${name}: it has expired or was revoked. Paste another one, or delete it.`,
    cannotReadGated:
      'This token may not read models with restricted access. On Hugging Face, allow it to read the public gated repositories you can access, then check again.',
    manageTokens: 'See my tokens on Hugging Face',
    deleteToken: 'Delete the token',
    deleteQuestion: 'Delete the token from this computer?',
    deleteForgets: 'LibrIA will no longer download models with restricted access.',
    deleteStillValid: 'The token stays valid on Hugging Face until you revoke it there.',
    cancel: 'Cancel',
  },
  chat: {
    conversation: 'Conversation',
    you: 'You',
    assistant: 'LibrIA',
    writing: 'LibrIA is writing…',
    waiting: 'Waiting for the model…',
    thinking: 'LibrIA is thinking…',
    /** On the folded reasoning, while the model thinks. */
    thinkingFor: (seconds: number) => `Thinking… ${seconds} s`,
    /** What the model thought before it answered; also the switch that turns it off. */
    reasoning: 'Reasoning',
    /** Names the menu of the levels of effort, for screen readers. */
    effort: 'Reasoning effort',
    effortHint: 'A higher effort can answer hard questions better, but takes longer.',
    efforts: {
      low: 'Low effort',
      medium: 'Medium effort',
      high: 'High effort',
    } satisfies Record<ReasoningEffort, string>,
    /** Names the menu of how long the model may think, for screen readers. */
    limit: 'Longest reasoning',
    limitHint: (tokens: string) => `The model must answer after ${tokens} tokens of reasoning.`,
    limits: {
      short: 'Short time',
      medium: 'Medium time',
      long: 'Long time',
    } satisfies Record<ReasoningLimit, string>,
    skipToAnswer: 'Skip to the answer',
    /** In its place once clicked: the model takes a few seconds to obey. */
    answerComing: 'The answer is coming…',
    interrupted: 'Stopped before the end',
    cutByLength: (tokens: string) => `Cut: maximum length reached (${tokens} tokens).`,
    cutByContext: (tokens: string) =>
      `Cut: the conversation fills the model’s window (${tokens} tokens).`,
    /** Names the notice below, for screen readers. */
    windowNotice: 'Length of the conversation',
    nearlyFull: (tokens: string, window: string) =>
      `This conversation takes ${tokens} of the ${window} tokens the model can read at once: its next reply may be cut.`,
    continue: 'Continue',
    /** Under a message of the user's that got no reply. */
    noReply: 'No reply.',
    /** Asks for the reply again, without sending the message again. */
    retry: 'Try again',
    emptyWithLittleEffort:
      'The model stopped without answering. Choose a higher reasoning effort, then try again; if it keeps happening, choose a larger or less compressed model.',
    emptyWithoutThinking:
      'The model stopped without answering. Turn reasoning on, then try again; if it keeps happening, choose a larger or less compressed model.',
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
      'This file holds only part of a model and cannot chat on its own. Choose the model’s main file: for a model split into several files, the first one, “…-00001-of-…”.',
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
    empty_reply:
      'The model stopped without answering. Try again; if it keeps happening, choose a larger or less compressed model.',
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
    token_missing:
      'This model has restricted access: its publisher asks users to accept terms on Hugging Face. To download it, accept them with your account, then give LibrIA a token of this account in the settings.',
    token_refused:
      'This model has restricted access, and Hugging Face refuses your token: it has expired, was revoked, or may not read such models. Check it in the settings.',
    terms_not_accepted:
      'This model has restricted access, and your Hugging Face account does not have it yet. Accept the terms on the model page, then try again; some publishers answer each request themselves, which can take a while.',
    invalid_token: 'This text cannot be a token. Copy the token again, whole, from Hugging Face.',
    keychain_unavailable:
      'No system keychain answers, and LibrIA keeps a token nowhere else. On Linux, install and start one (GNOME Keyring or KWallet, for example), then restart LibrIA.',
    keychain_locked: 'The system’s keychain is locked. Unlock it, then try again.',
    keychain_failure: 'The system’s keychain failed. See the logs for details.',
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
