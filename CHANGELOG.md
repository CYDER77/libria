# Changelog

All notable changes to this project are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Added

- GGUF models run with llama.cpp's own server, `llama-server`, in a process
  apart ([ADR 0002](docs/adr/0002-gguf-engine-llama-server.md)), through the
  new adapter `libria-llama-server`:
  - on the GPU, through Vulkan, when there is one, and on the processor
    otherwise;
  - each model's own chat template lays out the conversation, so Gemma 4,
    Inkling 2 and the others the built-in engine did not know can chat;
  - 153 architectures of chat models, from 128, among them LFM3 and
    Inkling 2;
  - the next reply of a conversation reads only the new messages;
  - the temperature and the top-p are those the model's file recommends;
  - a model that crashes llama.cpp no longer takes the app with it.

  The server listens on this machine only, on a random port, with a key per
  start. It ends with the app, even a killed one, on Linux (on Windows,
  written but never run). It stops before another model loads.
- `engines/llama-server.toml` pins the build of llama.cpp (v1.2.0,
  `b13368`) with the checksums and the licences of what it contains;
  `just fetch-engine` installs it, `just build-engine` builds it from
  source, and `just engine-capabilities` reads in its sources what it can
  run. `just dev` and `just build` install it when it is missing or older
  than its pin; `LIBRIA_ENGINE` picks another variant, such as `cpu`.
- `libria-gguf`: reads what a GGUF file's header says of its model, from
  the first bytes of the file, and says how many more it needs. No input or
  output of its own, so it will read files still on the hub too.
- Importing a GGUF file LibrIA cannot chat with is refused, with the
  reason: a vision projector or another companion of a model, part of a
  model, a model of another kind (embeddings, voices…), an architecture
  llama.cpp does not know, no chat template, a damaged header. The two
  new reasons, `companion_file` and `not_chat_model`, are given when a
  model is loaded too.
- In `libria-application`: `InferenceError::EngineCrashed` and
  `InferenceError::EngineTimedOut`, for an engine in a process apart. The
  desktop app reports both as an `engine_failure`.
- In the desktop app: Discover marks a GGUF repository LibrIA cannot
  chat with, as it did safetensors ones: "not supported yet" for an
  architecture the pinned llama.cpp does not know, "not a chat model"
  for one it knows that does not chat. Its files and the licence dialog
  say so before a download. Each result names the architecture of each
  format it offers.

- Discover no longer offers the files that go with a model and cannot
  chat alone: vision projectors (`mmproj-….gguf`), drafts (DFlash, DSpark,
  EAGLE-3 and those named so), encoders, VAEs, vocoders and voice
  tokenizers, importance matrices and LoRA adapters, told by their names, as
  the multi-token prediction heads already were. A head named after its
  model (`…-MTP-….gguf`) is told from the whole models that have the same
  word in their names by its size, under a tenth of most of the
  repository's models.
- A GGUF file is refused as a companion, at import and at load, when it
  gives itself any type but `model` (`general.type`), or when it holds no
  layer of the model it names, such as embeddings published apart.
- A model that cannot run says why, by the same reasons in the catalogue,
  the census, an import and a load. New ones: a damaged or truncated file
  (`damaged_file`), weights of a type the engine does not know
  (`unsupported_quantization`, naming it), and for a GGUF model too little
  memory, with what it needs and what is free. The missing file of a
  folder and an architecture not supported are named in the message too.
- When `llama-server` fails to load a model, its error lines give the
  reason when they can, and its last lines are shown as technical details,
  folded, to copy into a bug report. They name the model's file, never the
  user's folders.
- A reasoning model's thinking is kept and shown apart from its answer:
  folded above it, with the seconds it lasts while the model thinks, and a
  click to read it, even live. Under the message field, a switch turns it
  off for the conversation, with a model that obeys, such as Qwen3.8. With
  GGUF models, "Skip to the answer" cuts it short, and it stops at the
  length chosen, so that the answer keeps room (not with gpt-oss,
  whose replies the pinned llama.cpp then breaks). An earlier reasoning goes back to the model only if its template reads it, and while
  there is room for a full reply.
- A reply cut by a limit says which: its length, with a
  button to go on in the same message, or a full context window, with a
  button to start a new conversation. Both used to look finished.
- A message that got no answer (the model stopped before its first word,
  failed, or only thought) says so, with a button to try again: the message
  is not sent twice, and the button is still there after a restart. The
  error of an empty reply says what to do, and advises to turn the reasoning
  on when it is off, or to choose a higher effort: heavily compressed models
  often write nothing without it.
- The conversations' file gains a migration: a reply's reasoning, why it was
  cut, and each conversation's choice to let the model think. The reasoning
  of older replies, kept between `<think>` tags, moves out of their text.
- In `libria-candle`: reasoning told from the answer by `<think>` and
  `</think>`, and replies that go on.
- In `libria-candle`: a model whose numbers outgrow F16 is loaded again in
  F32, for twice the memory, instead of writing "!" without end:
  DeepSeek-R1-Distill-Qwen-1.5B works. Each model is tried on a short
  prompt as it loads. A reply that meets such numbers later fails, where it
  went on with "!".
- Beside that switch, two menus: how hard the model thinks (low, medium or
  high effort, for the models that know levels, such as Muse Glimmer 1.5 and
  gpt-oss) and how long at most (1,024, 2,048 or 4,096 tokens, never more
  than half the longest reply). Each conversation keeps its own. The effort
  is low by default: left to itself, Muse Glimmer 1.5 thinks as hard as it
  can, 75 s before it answers a simple question, and 9 s with a low effort.
- "Skip to the answer" and the longest reasoning work with Muse Glimmer and
  Muse Spark: the pinned llama.cpp said that it ended their reasoning and did
  nothing (a workaround, ADR 0002).
- "Skip to the answer" shows at once that the click was heard: the model takes
  from one to a few seconds to close its reasoning.
- The conversations' file gains a migration: the effort and the length of the
  reasoning. Older conversations get a low effort and a medium length.
- `just test-thinking`: the rules of a model that thinks, on real ones.
- Each model gets the context window it was trained for, shortened only to
  leave a tenth of the computer's memory free (1 GiB at least), in place of
  4,096 tokens for all. A model without the memory for 16,384 tokens (or for
  its own maximum, when shorter) is refused.
- The longest reply follows the window: a quarter of it, 8,192 tokens at
  most, or half for a model that thinks, 16,384 at most.
- LibrIA counts a conversation's tokens before the model reads it, and says
  above the message field when a full reply may no longer fit, with a button
  to start a new conversation.
- My models shows, for the model in use, its context window, its longest
  reply and its sampling settings (temperature, top-k, top-p, min-p), and
  whether each comes from the model or is a usual value.
- Safetensors models use the temperature, top-k and top-p of their
  `generation_config.json`, in place of 0.8 and 0.95 for all.
- A model split into several GGUF files (`…-00001-of-00003.gguf`), as large
  ones are published, is one choice of its repository: the size and the
  memory are those of all its parts, which are downloaded, checked and removed
  together, and it loads from the first. The start of every part is read
  before the rest is fetched, so that weights LibrIA cannot read in the last
  one do not cost the whole download. Importing its first part takes the
  others, beside it. A repository of which LibrIA can use nothing shows all
  its files with their reasons, unfolded.
- A repository's files say how much of the model each one keeps, from
  "Extremely compressed" to "Unquantized", and one is suggested: the most
  precise of those that fit in the free memory with a useful context window.
  When none fits comfortably, a sentence says how much memory the smallest
  wants.
- A file said to be coarse by its name has its header read before its
  download, as one not judged has: its real bits per weight then replace
  what the name says. Qwen3.8-27B `UD-Q2_K_XL`, which mixes types and keeps
  2.8 bits, loses its warning.
- Models with restricted access, whose publisher asks users to accept terms
  on Hugging Face, can be downloaded with a token of the user's account, given
  in the new **Settings** screen (paste it, check it, see whose it is, delete
  it; a read-only one is enough). It is kept in the system's keychain and
  nowhere else, by the new adapter `libria-keychain`, and sent only to Hugging
  Face, only for a repository that refuses an anonymous request: searches and
  other downloads stay anonymous. Without a keychain, LibrIA says so and keeps
  no token.
- A repository with restricted access says why it cannot be downloaded, before
  the download, and leads to where that is solved: no token, a token refused,
  or terms not accepted yet.
- LibrIA has its logo: as the app's icon, beside its name in the top bar,
  and on the first screen. On Linux, `just install-launcher` adds the app
  to the desktop's applications, which Wayland needs to show the icon of
  its windows.
- A safetensors model says before its download whether LibrIA can run it:
  by the file it lacks (`tokenizer.json`, for one), by how it is compressed
  (GPTQ, AWQ, bitsandbytes, FP8, and MLX's, which names no method), and by its
  class of network, since one that scores texts does not chat.
- Under the files of a safetensors model, **Use a GGUF version** leads to the
  most downloaded GGUF versions of the same model, as their publishers declare
  them: at once when LibrIA cannot use the model as it is, or it is too large
  for the free memory, folded otherwise. For a compressed model, they are most
  often those of the model it was made from.
- Safetensors models of 20 more architectures, in place of Qwen2 and Qwen2.5
  alone: Qwen3 and its experts, Qwen3.5 (with Qwen3.6, Qwen3.8 and Ornith)
  and its experts, Llama, Mistral, Mixtral, Ministral 3, Phi-3 and Phi-4,
  SmolLM3, Gemma 2 and 3, Granite 3, OLMo 2 and 3, and Muse Glimmer. Of a
  model that also reads images, the part that writes text. In the census, 67
  of the 200 most downloaded safetensors repositories are usable, from 22.
  Each network gives the scores of Hugging Face's transformers on a tiny
  model; Qwen3, Qwen3.5, Llama, Ministral 3, Phi-4-mini and SmolLM3 were
  tried on real ones (`just test-families`), the others not yet.
- In `libria-candle`: chat templates may ask for the date, and mark what a
  training learns (`{% generation %}`); the levels of reasoning effort a
  template knows are offered; Muse's way of marking its reasoning is told
  from its answer.

### Changed

- A safetensors model stored in F32 is said to need the memory it takes once
  loaded in F16, half its files, where it was said to need twice as much.
- Safetensors weights numbered with more digits, or from 0, as DeepSeek's
  distilled models and MiniCPM5's are, are no longer said to miss files.
- In `libria-domain`: `EngineAbilities` gains `network_classes` and
  `loaded_number_bytes`, `ModelFacts` and `FormatFacts` gain `network_class`
  and `weight_count`, `RepositoryFacts` gains `quantized_from`. In
  `libria-application`: `ModelCatalog` gains `gguf_versions`, with a use case
  of the same name, and the desktop app a command.
- Discover's "fits in memory" follows the rules of a load: a file said to fit
  loads with 16,384 tokens or more and leaves the memory margin; one that
  needs the margin is said to be tight. What a conversation takes is read in
  the first 64 KiB of the repository's smallest GGUF file, or in its
  `config.json`, when the repository is opened.
- In `libria-domain`: the reason `Gated` is `AccessRefused`, with why
  (`AccessRefusal`), and `ModelFacts` takes an `Access`. In
  `libria-application`: `CatalogError` and `DownloadError` have the same
  `AccessRefused`, `ModelCatalog` gains `check_access`, and the ports
  `SecretStore` and `CatalogAccounts` are new. In the desktop app: the error
  code `access_denied` gives way to `token_missing`, `token_refused` and
  `terms_not_accepted`.
- The reason `split_model` is gone: a split model without all its parts is
  an `incomplete_model`. In `libria-domain`, `SplitPart` replaces
  `ModelFile::is_split_part` and `split_model_name`, and
  `CandidateForm::Split` and `Reason::SplitModel` are gone.
- The warning of a coarse quantization is now two: less than 2 bits per weight
  (`very_coarse_quantization`), and less than 2.75. In `libria-domain`,
  `Quality` replaces `Quantization::is_coarse`, `Quantization::is_float` and
  `ModelPackage::is_unquantized`. In the desktop app, `list_model_files`
  gives `quality` in place of `unquantized`, `worthChecking` and
  `suggestion`; `check_model_file` answers with a verdict and a quality.
- A resumed download counts at once what it has of every file of the model.
- The memory of a graphics chip that shares the computer's is no longer
  counted twice when a GGUF model is checked.
- When a GGUF model crashes or lacks memory with the window chosen for it, it
  is loaded once more with the shortest one.
- In `libria-candle`: a conversation is read by blocks of 256 tokens, and the
  place of each token is computed in F32, through a Qwen2 network of its own
  (a workaround, ADR 0001). Past 2,048 tokens, models used to lose the order
  of the words.
- In `libria-application`: the `InferenceEngine` port gains `settings` and
  `count_tokens`, `ReplyListener` gains `on_context`, and `ModelCatalog`
  gains `conversation_memory`.
- In the desktop app: `load_model` resolves with `{ thinking, settings }`; new
  event `context-use`.
- In `libria-domain`: the choice to let the model think is a `ThinkingChoice`
  (whether, `ReasoningEffort`, `ReasoningLimit`) in place of a boolean, in
  `Conversation`, `GenerationParams`, and the use cases and commands that take
  it. `ThinkingControls` gains the levels of effort the model knows.
- A model refused before the engine tries to load it leaves the one in use
  loaded, and the screen says so. GGUF files are checked before
  `llama-server` starts: their header, their tensors' types, their length
  and the memory they need.
- In `libria-application`: `InferenceError::Unusable` holds the domain's
  `Reason` and the engine's own words, in place of `IncompleteModel`,
  `CompanionFile`, `NotChatModel`, `MissingModelFile`,
  `UnsupportedArchitecture`, `NotEnoughMemory`, `MissingChatTemplate` and
  `UnsupportedChatTemplate`. The `InferenceEngine` port gains `check_model`
  and `held_bytes`. A GGUF file whose header is damaged is refused at
  import as `damaged_file`, no longer as `unsupported_format`.
- The commands `import_model` and `load_model` fail with an object: the
  code, what the message needs (a name, two sizes), the technical details,
  and for a load whether the model before is kept (`modelKept`).
- In `libria-application`: `InferenceEngine::generate` returns why the
  reply ended (`StopReason`); each chunk comes with its part of the reply
  (`ReplyPart`), to `ReplyListener` too, and is answered by what to do next
  (`NextStep`). The port gains `thinking_controls`. New use cases:
  `continue_reply`, `retry_reply` and `set_thinking`; new
  `GenerationQueue::end_reasoning`.
- In the desktop app: `load_model` resolves with what can be asked of the
  model's thinking, `create_conversation` takes the choice to think, a
  message has a `reasoning` and an `interruption` in place of
  `interrupted`, and a chunk of a reply is `{ part, text }`. New commands:
  `continue_reply`, `retry_reply`, `end_reasoning` and `set_thinking`.
- In `libria-domain`: the temperature and the top-p of `GenerationParams`
  are optional, and left out by default, so that an engine can apply what
  the model recommends.
- Messages left without a reply (a crash, an engine error, a stop before
  the first word) reach the model as one with the next, a blank line
  between them: many chat templates refuse two messages in a row from the
  user. The conversation shown and kept does not change.
- In `libria-application`: `ModelLibrary::import` and `import_local_file`
  take what the engine of GGUF models can run (`EngineAbilities`).
- Discover lists only the models that write text: a GGUF repository
  filed under another task (speech, images, video, embeddings…) is left
  out; one filed under no task, as many chat models are, is kept.
- In `libria-domain`: `RemoteModel` names the architecture of each
  format, `gguf_architecture` beside `safetensors_architecture` (renamed
  from `architecture`), and `RemoteModel::architecture(format)` gives
  the one of a format it offers. The `ModelCatalog` contract checks both.
- In `libria-hub`: the search asks the hub directly, with the same HTTP
  client, rather than through hf-hub, which cannot ask for the GGUF
  architecture (the hub's `expand` parameter). It follows the hub's
  pages until a page is full, and a refusal for too many requests now
  says how long to wait.
- In the desktop app: the `search_models` command gives each repository's
  `architectures` (format, name, and `supported`, `unsupported` or
  `not_chat`) in place of `architecture` and `architectureSupported`.
- `libria-candle` runs every family with one network of its own instead of
  candle's (ADR 0001), and `CandleEngine::new` takes a `Clock`.
- A folder of compressed safetensors weights (FP8, AWQ…) is refused for that
  reason when it is imported or loaded: some loaded, and wrote nonsense.
- The memory announced for a safetensors model counts Gemma's weights in 32
  bits, as they load, and only the layers that grow with the conversation.

### Removed

- `libria-llama` and the `llama-cpp-2` crate it was built on: LibrIA no
  longer compiles llama.cpp, so a build needs neither `cmake` nor `clang`.
  GGUF models no longer run on macOS, where nothing yet ends
  `llama-server` with the app.

## [0.4.0] - 2026-12-04

Safetensors models: found, downloaded and run from the app, with
candle, beside GGUF models, one model in memory at a time whichever its
format.

### Added

- In `libria-domain`: the `Safetensors` model format, whose models are
  folders; a model's descriptor names its file (GGUF) or its folder
  (safetensors).
- In `libria-application`: the `engines` module, whose `EngineRegistry`
  maps each model format to its inference engine and is an engine
  itself: a model is loaded by the engine of its format, with one model
  in memory at a time whichever engine holds it, and a format no engine
  runs is refused as unsupported. The `InferenceEngine` port gains
  `unload_model`. The `InferenceEngine` contract suite
  (`inference_engine_contract!`), which the fake engine, the registry
  and llama.cpp's engine run; its rules that need a chat model are
  ignored for llama.cpp unless `just test-model` runs them.

- `libria-candle`, the inference adapter for safetensors models, with
  candle (ADR 0001): Qwen2 and Qwen2.5 models, the chat template of the
  model run with minijinja, the model's folder checked file by file
  before it loads, and a model refused when it needs more memory than
  the computer has to spare. CPU by default, `cuda` and `metal`
  features. It runs the engine contract; `just test-safetensors` runs
  its rules that need a real model.
- The `InferenceError` port gains `MissingModelFile` (naming the file a
  model's folder lacks), `UnsupportedArchitecture` (naming it) and
  `NotEnoughMemory` (with the bytes needed and free); the desktop app
  reports them with error codes of their own (`missing_model_file`,
  `unsupported_architecture`, `not_enough_memory`), translated, their
  details in the log.
- Safetensors models in the desktop app: Discover searches GGUF models,
  safetensors models or both (a format filter), shows each repository's
  formats and architecture, and marks an architecture this version
  cannot run. A safetensors model is one choice, named after its
  repository, downloaded as one unit: every file it needs (weights,
  configuration, tokenizer), all or nothing, the others left out. An
  unquantized model too large for the free memory gets a warning with the
  memory it needs, repeated before the download. My models shows each
  model's format and imports a safetensors model's folder. The desktop
  app runs safetensors models with candle, so one session can chat with a
  GGUF model, then a safetensors one (`just test-both-formats`).
- Small files a repository keeps in Git (a model's configuration and
  tokenizer) are checked by their Git blob id, the SHA-1 the hub gives
  them, as large ones are by their SHA-256.
- Migration 5 of the database: the files of each downloaded model and of
  each unfinished download, and each model's format.

### Changed

- The desktop app loads models through the engine registry, with
  llama.cpp for GGUF models and candle for safetensors models. It sets
  `RAYON_NUM_THREADS` to the number of physical cores at start, unless
  already set, since candle writes at half speed otherwise; development
  builds optimise candle's crates, unoptimised some 65 times slower.
- The application's catalogue, downloads and library work on a model as
  a set of files (`ModelPackage`): a search may name a format, a
  repository's file list gives one choice per model with the memory it
  needs, a download fetches every file of its model, and a model of the
  library may be a folder, its size the sum of its files, removed with
  every file the library wrote for it (an imported folder is never
  deleted). The downloader port's `partial_size` becomes `bytes_on_disk`.
- `FakeEngine` can be told the format it runs, a context window, and
  paths it refuses to load, and writes at most `max_tokens` chunks.
- `libria-llama`'s real-model tests are now its run of the engine
  contract (`tests/contract.rs`).
- A refused load leaves no model loaded, not even the one before:
  `load_model` unloads the engine when it fails. An engine may keep its
  model when it refuses another before reading it (a damaged GGUF file,
  a safetensors folder that lacks a file), but the window then said that
  no model was loaded while that model kept its memory, and it could be
  removed from the library while still in use.
- `finish_download` takes the downloader, to delete the files of a
  download cancelled as its transfer ended, and fails only when they
  cannot be deleted (the desktop app logs it). `FakeModelDownloader`
  can be told to fail its deletions (`refusing_to_discard_with`).

### Fixed

- A download cancelled just after its transfer had stopped (paused,
  failed, or even complete) kept its files on disk, out of the list,
  until the clean-up of abandoned downloads three days later; a complete
  one even entered the library. What the user asked for now wins: its
  files are deleted and nothing enters the library.
- Three tests of the desktop worker failed now and then: two paused or
  closed the app before the download had reached the point they
  assumed, and one sent a message before the coordinator knew the
  engine had stopped. They now wait for the download to stand where they
  need it, and send that message to another conversation.

### Known limitations

- Safetensors models run with candle only in the Qwen2 family (Qwen2,
  Qwen2.5); Discover marks the other architectures, and they are
  refused when they load. Their weights are not quantized: about two
  bytes of memory per weight, and slower replies than a `Q4_K_M` GGUF
  file of the same model.
- Switching from a GGUF model to a safetensors one, or back, gives the
  first model's memory back; about 100 MB stay with the system's
  memory allocator, reused by the next model.
- The memory hint of Discover counts the model loaded as taken, so it
  is pessimistic when the model chosen would replace it.
- Models published in several files (`…-00001-of-00003.gguf`) are not
  listed, and repositories with restricted access are refused: LibrIA
  uses no Hugging Face account. Download those yourself and import them.
- The model is not reloaded at start, and a refused load unloads the
  model in use before.
- A crash, or a kill, loses the reply being written (the user's message
  is kept), and so does closing the window while the model still reads
  a long conversation before its first word.
- A full context window still ends a conversation, and a reply cut
  short by a limit is recorded as complete.
- GGUF models of an architecture unknown to the bundled llama.cpp, such
  as LFM3, and chat formats its built-in template engine does not
  recognise, such as Gemma 4, are refused.
- The desktop app runs models on the CPU only; generation settings
  cannot be changed.
- No installer; tested on Arch Linux only.

## [0.3.0] - 2026-12-03

Models from Hugging Face: search, download and a library of the models
on the computer, all from the app, which goes online only when asked.

### Added

- The models screen, in place of the conversations, with two tabs.
  **Discover** searches Hugging Face once the user stops typing (the
  most downloaded GGUF repositories while the field is empty), shows each
  repository's author, downloads, licence and restricted access, and
  lists its files with their quantization, size and whether they fit in
  the free memory (fits, tight, too large). **My models** lists the
  downloads and the models on the computer (size, origin, licence, in
  use, file missing), loads one, removes one after a confirmation that
  says whether its file is deleted, and imports a file without loading
  it.
- Downloads from the app, one at a time, with progress, speed and time
  left, pause, resume, retry and cancel; they go on while the user
  chats, and the top bar shows how far they have gone. Every download
  first shows the repository's licence, with a link to its page and the
  reminder that LibrIA's licence does not cover models, and waits for
  the user to tick that they accept it. Clear messages for no network,
  restricted access, too little disk space (with the space needed and
  left), timeouts, rate limits (with the wait when Hugging Face says),
  missing files, cut connections and damaged files.
- In `libria-application`: the `SystemMemory` port (with
  `FakeSystemMemory`); the `downloads` module, whose `DownloadQueue`
  runs downloads one at a time and carries a pause or cancel signal to
  the one running; use cases `request_download`, `run_download`,
  `finish_download`, `cancel_download` and `list_local_models`. The
  fake downloader's clones share one disk.
- Commands `list_models`, `remove_model`, `search_models`,
  `list_model_files`, `list_downloads`, `start_download`,
  `pause_download`, `resume_download` and `cancel_download`; events
  `downloads` and `library`; error codes `model_loaded`, `offline`,
  `timed_out`, `rate_limited`, `repository_not_found`,
  `remote_file_not_found`, `access_denied`, `catalogue_unavailable`,
  `network_failure`, `download_storage_failure`,
  `not_enough_disk_space` and `checksum_mismatch`, translated.
- `ModelFile::is_split_part`, `DownloadProgress::none`,
  `RepositoryId::name` and `HubCatalog::page_url`.
- The desktop app reads the memory to spare with `sysinfo` (MIT), the
  version `hf-xet` already uses.

- The model catalogue in the domain: `RepositoryId` ("owner/name", whose
  owner is the author), `RemoteModel` (licence, downloads, gated),
  `ModelFile` (name, size, SHA-256), `RemoteFile`, `LocalModel` (a file
  on disk, downloaded from a `RemoteFile` or imported), and
  `DownloadProgress`. `Quantization` reads the quantization from a file
  name ("Q4_K_M", "IQ3_XXS", "Q8_0", "BF16"...), folders and split-file
  part numbers included. New errors `InvalidRepositoryId`,
  `EmptyFileName`, `InvalidChecksum` and `ProgressBeyondTotal`.
- `estimate_memory_fit` tells whether a model file fits in an amount of
  memory (fits, tight or too large), counting a fifth more than the file
  for the context's cache and the computation; its documentation says
  what this estimate does not know.
- Ports `ModelCatalog` (search paged by an opaque cursor, list a
  repository's files), `ModelDownloader` (one file, progress and
  cancellation, resumed from its partial file, giving the SHA-256 of
  what it wrote) and `ModelLibrary` (list, add, remove, import a file
  where it is), with in-memory fakes.
- Use cases `search_models`, `list_model_files`, `remove_local_model`
  and `import_local_file`, and the download use cases above. A download is refused
  when the disk cannot hold the bytes still missing, deleted when
  cancelled or when its SHA-256 is not the catalogue's, kept when cut by
  a failure so the next download continues it, and enters the library
  only once complete. Removing a downloaded model deletes its file;
  removing an imported one never does.
- New application errors `Catalog`, `Download`, `Library`,
  `NotEnoughDiskSpace`, `ChecksumMismatch` and `ModelLoaded`.
- `libria-hub`: the model catalogue on the Hugging Face hub, through the
  official `hf-hub` crate (version 1). Search lists GGUF repositories,
  most downloaded first, with their licence and gated status; listing a
  repository gives its GGUF files with the size and SHA-256 the hub
  publishes. Downloads go to a models folder the caller chooses
  (`<owner>/<name>/<path>`, never the shared Hugging Face cache), report
  their progress, stop at once when cancelled, keep a `.part` file that
  the next download resumes with a byte range, and give the SHA-256 of
  the whole file. A file name that would lead out of the models folder
  (`..`, an absolute path) is refused before anything is asked, written
  or deleted. Gated, missing or
  private files, no network, timeouts and rate limits are typed errors.
  `just test-hub` runs its tests against the real hub.
- Contract test suites of `ModelCatalog` and `ModelDownloader` in
  `libria-application` (`test-support` feature), run against the
  in-memory fakes and against `libria-hub` on a fake hub.
- `CatalogError` gains `Offline`, `TimedOut` and `RateLimited`;
  `DownloadError` gains `NotFound`, `Offline`, `TimedOut` and
  `RateLimited`. `RepositoryNotFound` also covers a private repository.
- The library of model files is kept on disk: `libria-store`'s
  `SqliteModelLibrary`, in the same database file as the conversations
  (migration 3, table `models`: path, size, time added, whether the file
  was missing, and for a download its repository, file name, SHA-256 and
  licence). An import reads the file's first bytes and refuses a file
  that does not start like GGUF, whatever its extension; removing a
  model deletes a downloaded file, never an imported one, and keeps the
  model when its file cannot be deleted.
- Reconciling the library with the disk (`ModelLibrary::reconcile`,
  use case `reconcile_library`) marks a model whose file is gone as
  missing, and keeps it, so that it comes back with its file.
- Abandoned downloads: `ModelDownloader::discard_partials_written_before`
  deletes the partial files no one wrote to since a cutoff;
  `discard_abandoned_downloads` sets it three days back
  (`ABANDONED_AFTER`). `libria-hub` looks for `.part` files at any depth
  of its models folder, by their modification time, and follows no
  link.
- At start-up, before the window opens, the desktop app reconciles the
  library (a model that lost its file is logged as a warning) and
  deletes the downloads abandoned in its models folder (`models/` in the
  data folder, `models-dev/` for development builds). A failure is only
  logged.
- Command `import_model`, and error codes `model_not_in_library` and
  `library_failure`, translated.
- The `ModelLibrary` contract suite (`contract::model_library`, which
  reaches the library's disk through `LibraryDisk`), run against the
  in-memory fake and the SQLite library; new rules in the
  `ModelDownloader` suite for abandoned downloads.
- Use case `find_local_model`. In the domain, `ModelFormat::from_signature`
  tells a file's format by its first bytes, `Timestamp::earlier_by` goes
  back in time, and a `LocalModel` knows when it was added, its licence
  (downloaded models), whether its file is missing, its file name, and
  the descriptor to load it with.
- Downloads outlive the app: closing it, even in the middle of a
  download, keeps what arrived, and the download comes back paused in
  My models at the next start, to resume or cancel. None restarts by
  itself. Port `DownloadList` (with `FakeDownloadList` and a contract
  suite), `SqliteDownloadList` in `libria-store` (migration 4, table
  `downloads`: what the user asked for, in order, with the licence they
  accepted), and use cases `keep_downloads` and `restore_downloads`.
  `discard_abandoned_downloads` forgets the downloads whose bytes it
  deletes, and a download whose model is in the library already is
  forgotten as the app starts.
- A file that a download left complete, the app closing before its
  model entered the library, is checked again rather than fetched again
  (a new rule of the `ModelDownloader` contract).
- Pause and cancel take effect at once, even while Hugging Face is slow
  or silent, or while a resumed download reads back what it kept.
  `libria-hub` saves the SHA-256 computation of the kept bytes beside
  the partial file (`<file>.part.state`), so resuming a large download
  no longer reads back gigabytes first; a saved state that does not fit
  is ignored, and the whole file decides before a download is ever
  deleted for its checksum. Development builds compile `sha2` optimised:
  unoptimised, it read back 7.7 GB in two and a half minutes.
- LibrIA goes online only when asked: nothing is sent at start-up, and
  the models screen opens on My models, so only the user opens
  Discover. The desktop app tells `hf-hub` and `hf-xet` to send no
  telemetry and no token of a Hugging Face login made with other tools
  (`libria_hub::PRIVATE_ENVIRONMENT`, set first thing in `main`). The
  file listing follows the hub's next page only on the hub's own site.
- A download whose transfer panics fails with the `internal` code (new
  application error `TransferStopped`) and keeps what arrived; the
  downloads after it go on.

### Changed

- The model picker (the empty state's button, "Change model") opens the
  models screen, on My models even while the library is empty: Discover
  goes online as it opens. `load_model` takes the path of a model of the library
  (`model_not_in_library` otherwise), and the use case `load_model` a
  `LocalModel`. The model's name now comes from the library, no longer
  from the shell.
- `list_model_files` takes the system memory and the downloader: each
  file says whether it fits in the memory to spare and how many bytes
  an earlier download left; the parts of split models are left out.
  `remove_local_model` refuses the model loaded.
- `ChatWorker` runs a third thread, for downloads, and `spawn` takes its
  ports and its events as `WorkerPorts` and `WorkerEvents`; it keeps the
  downloads through `WorkerPorts::download_list`. The desktop
  app opens one Hugging Face client at start-up, for the catalogue and
  the downloads; if it cannot be set up, the app ends with an error in
  the log.
- `ModelLibrary::import` takes the time the file is added and refuses a
  file that is not GGUF (`LibraryError::UnsupportedFormat`);
  `import_local_file` takes the clock. `ModelOrigin::Downloaded` holds
  the catalogue's file and the licence. `ChatWorker::spawn` takes the
  model library.
- The desktop app depends on `libria-hub`. `libria-store` enables
  rusqlite's `fallible_uint` feature, to store file sizes (`u64`).
- The model runs on one thread per physical core, instead of llama.cpp's
  4: on a 12-core processor, a 10 GB model reads the conversation and
  writes its reply about twice as fast (`LlamaSettings::threads`, set by
  the desktop app from `sysinfo`).

### Fixed

- While a reply was written, scrolling past the end of the conversation
  scrolled the whole page, with a second scrollbar, and the message
  field moved up out of place. The words "Writing…" kept for screen
  readers sat at the bottom of the conversation, out of the list that
  should hold them; `.visually-hidden` now pins them to its top corner.
- A slow scroll up while a reply was written, as with a touchpad, was
  pulled back to the bottom at each new word: the list followed the
  reply while the user was within 48 px of its bottom. Now the first
  move up, however small, stops the following; coming back down near
  the bottom starts it again.
- A file holding only part of a model, such as Unsloth's multi-token
  prediction heads (`MTP/mtp-….gguf`), crashed the app at the first
  question: the bundled llama.cpp loads it, then reads layers it does
  not have. Loading now reads the file's header and refuses a file
  missing some of its model's layers, with the new error code
  `incomplete_model` (`InferenceError::IncompleteModel`), and Discover
  no longer lists these heads (`ModelFile::is_multi_token_prediction_head`).

### Known limitations

- Models published in several files (`…-00001-of-00003.gguf`) are not
  listed, and repositories with restricted access are refused: LibrIA
  uses no Hugging Face account. Download those yourself and import them.
- A partial download no one wrote to for three days is deleted at the
  next start, and its download forgotten.
- The model is not reloaded at start: the conversation open last is
  shown again, but a model must be chosen before writing.
- A crash, or a kill, loses the reply being written (the user's message
  is kept), and so does closing the window while the model still reads
  a long conversation before its first word.
- A full context window still ends a conversation, and a reply cut
  short by a limit is recorded as complete.
- Models of an architecture unknown to the bundled llama.cpp, such as
  LFM3, and chat formats its built-in template engine does not
  recognise, such as Gemma 4, are refused.
- The desktop app runs the model on the CPU only; generation settings
  cannot be changed.
- No installer; tested on Arch Linux only.

## [0.2.0] - 2026-12-02

Several conversations with one model, kept on disk and listed in a
sidebar.

### Added

- Conversations have a title, creation and update times, and the name of
  the model that last replied. The title is taken from the first user
  message (tidied, cut to 80 characters with an ellipsis) until the user
  picks one; a chosen title is never blank nor longer than 80
  characters. Renaming does not change the update time.
- Ports `ConversationRepository` (save, load, list summaries most
  recently updated first, delete), `Clock` and `IdGenerator`, with
  in-memory fakes; `InferenceEngine::loaded_model` says which model would
  reply.
- Use cases `create_conversation`, `list_conversations`,
  `open_conversation`, `rename_conversation` and `delete_conversation`.
- `libria-store`: conversations are kept in a SQLite file (`rusqlite`,
  SQLite bundled), with foreign keys and write-ahead logging on, and
  versioned schema migrations applied at start-up in one transaction. A
  file made by a newer version of the app is refused and left as it is.
  A conversation is stored between turns: one saved in the middle of a
  reply loads back without it, ready for the next message (migration 2
  drops the column where migration 1 recorded a reply in progress, which
  would have left such a conversation refusing every message).
- A contract test suite of `ConversationRepository` in
  `libria-application` (`test-support` feature), run against both the
  in-memory fake and the SQLite store.
- `Conversation::restore` and `Message::restore` rebuild stored
  conversations and messages, checking the domain's rules (new errors
  `MisplacedSystemMessage` and `InterruptedNonAssistantMessage`);
  `ConversationParts::from` takes a conversation apart for a store. A
  reply in progress is not one of the parts.
- `GenerationQueue` in `libria-application`: several conversations share
  one loaded model. One reply is written at a time, first asked first
  written; each conversation is idle, queued or generating, and every
  change is reported. A queued reply can be withdrawn and a running one
  stopped, without touching the others. Loading a model is refused while
  a reply is queued or being written (`ModelInUse`) or another model
  loads (`ModelLoading`); a message sent during a load waits for it.
- Use cases `submit_message`, `start_next_reply`, `write_reply` and
  `finish_reply` move a message and its reply through the queue; only
  `write_reply` touches the engine, so it can run on a thread of its own.
  Port `ReplyListener` hears a reply's chunks and how it ended, with the
  fake `FakeReplyListener`; `FakeEngine::echoing` repeats the last
  message, so each conversation gets a reply of its own.
  `GenerationQueue::cancel_all` withdraws every waiting reply and stops
  the one being written.
- Closing the window while the model writes keeps the reply so far,
  marked as stopped before the end, then closes the database cleanly
  (`ChatWorker::shut_down`, run on Tauri's `RunEvent::Exit`, waits at
  most 2 seconds). Tauri ends the process as soon as the window is
  closed, so without it the reply was lost and the database never
  closed.
- When the conversations cannot be opened at start (a damaged file, one
  made by a newer version, a data folder that cannot be made), the
  window opens and says what could not be opened, where, and what to do,
  in English and French (command `startup_problem`); the log has the
  details.
- Development builds (`just dev`) keep their conversations in
  `libria-dev.db`, beside the built app's `libria.db`.
- Desktop commands `create_conversation`, `list_conversations`,
  `open_conversation`, `rename_conversation` and
  `delete_conversation`, and the `generation-state` event that pushes
  each conversation's state to the page. New error codes `model_in_use`,
  `conversation_not_found`, `storage_failure`, `empty_title` and
  `title_too_long`.
- The desktop screen holds several conversations, listed in a sidebar
  under today, yesterday and earlier, the most recently updated first.
  New conversation button and shortcut (Ctrl+N, ⌘N on macOS); nothing is
  saved until the first message. Rename in place (button, double click
  or F2; Escape keeps the old title, a blank one is ignored); delete
  after a confirmation that says when a reply in progress will be
  stopped. A reply keeps streaming into its conversation while another
  is shown, and each row shows whether its reply waits or is being
  written. The conversation open last is reopened at start. The sidebar
  folds away, and on a narrow window (below 760 px) opens over the
  conversation; the window is at least 400 px wide. All new texts are in
  English and French.
- Tests that kill the app in the middle of a reply and start it again on
  the same file (`tests/crash.rs`), and that open an empty database file,
  one at schema version 1 and a data folder left by 0.1.0.
- `docs/RELEASING.md`: the release checklist, and the manual test script
  to run on the built app.

### Changed

- `send_message` is replaced by the four use cases of the queue. The
  user's message is saved as soon as it is sent, before its reply waits,
  and the reply once it ends, so a crash loses at most the reply in
  progress. The reply is added to the conversation as stored when it
  ends: a title changed meanwhile is kept, and a conversation deleted
  meanwhile stays deleted.
- `delete_conversation` takes the queue: it withdraws the conversation's
  queued reply, or stops the one being written.
- The desktop worker keeps its conversations in a repository: `libria.db`
  in the user's data folder, opened before the window opens. Storage
  failures are logged with their details and reach the page as
  `storage_failure`.
- The desktop worker runs two threads: a coordinator, which keeps the
  conversations and the queue and answers at once, even while a reply is
  written or a model loads, and an engine thread. `send_message` and
  `stop_generation` take a conversation id, and `get_conversation` is
  replaced by `open_conversation`. A second message in a conversation
  that waits for its reply is refused as `busy`; a message in another
  conversation waits its turn instead. A panic in the engine stops it,
  and every request then fails with `engine_stopped`.
- The chat screen starts its conversation with the first message
  (`create_conversation`) and reloads it with `open_conversation`. The
  window may listen to events (`core:event:allow-listen` and
  `core:event:allow-unlisten`).
- `sha2` 0.11.2, yanked, is replaced by 0.11.3 in `Cargo.lock`.
- The app's version is written once, in `Cargo.toml`: `tauri.conf.json`
  no longer repeats it, and a test checks that `package.json` does.

### Known limitations

- The model is not reloaded at start: the conversation open last is
  shown again, but a model must be chosen before writing.
- A crash, or a kill, loses the reply being written (the user's message
  is kept), and so does closing the window while the model still reads
  a long conversation before its first word. Nothing marks the missing
  reply, and no action asks for it again.
- A full context window still ends a conversation: every new message in
  it is refused as too long.
- A reply cut short by `max_tokens` or by a full context window is
  recorded as complete, not as interrupted.
- Models of an architecture unknown to the bundled llama.cpp (from
  `llama-cpp-2` 0.1.161), such as LFM3, fail to load as an engine
  failure; models whose chat format the built-in template engine does
  not recognise, such as Gemma 4, are refused.
- The desktop app runs the model on the CPU only; generation settings
  cannot be changed.
- No installer; tested on Arch Linux only.

## [0.1.0] - 2026-11-29

The first release: chat with a local GGUF model in a desktop window.

### Added

#### Desktop app

- Tauri 2.12 desktop app in `apps/desktop` (executable `libria`) with a
  Svelte 5 chat screen:
  - an empty state inviting to choose a `.gguf` file (native dialog,
    filtered), a loading indicator, then the model's file name in the
    top bar with a button to change it;
  - the conversation with names in the left margin and streamed replies;
    it follows new text unless the user has scrolled up, and comes back
    down when the user sends a message;
  - a field where Enter sends and Shift+Enter starts a new line (not
    while an input method composes); Stop (or Escape) replaces Send
    while a reply is written and keeps the text so far, marked as
    stopped before the end;
  - replies rendered as Markdown (markdown-it, raw HTML off, images off)
    and sanitized with DOMPurify; code blocks with their language and a
    copy button; web links open in the default browser;
  - English and French texts switchable at run time, the system
    language by default, the choice remembered; failures shown as
    translated messages;
  - light and dark themes following the system, visible keyboard focus
    everywhere, reduced motion respected.
- `ChatWorker`: one thread owns the engine and the conversation and runs
  one long job (loading a model or writing a reply) at a time; a second
  one is refused as busy, and a stop flag interrupts a reply between two
  chunks.
- Tauri commands `load_model`, `send_message` (streams the reply through
  a Tauri channel), `stop_generation` and `get_conversation`; none blocks
  the UI thread.
- `ErrorCode`: failures cross to the frontend as stable snake_case codes,
  mirrored in `src/lib/api.ts` and translated by the UI; a test fails
  when the two lists differ.
- A log on the standard error output, through `tracing`
  (`tracing-subscriber`), that also carries llama.cpp's messages, such as
  the reason a model failed to load. Warnings and errors by default;
  `RUST_LOG` asks for more.
- A strict Content Security Policy for the window: resources from the
  app's own files only, connections to the IPC channel only, no plugins,
  frames, form submissions or `<base>`. It is applied by the built app.
- Minimal capabilities: the file picker (`dialog:allow-open`) and the
  opening of `http` and `https` links (`opener:allow-open-url`, scoped).

#### Inference

- `libria-llama` crate: `LlamaEngine`, the llama.cpp implementation of
  `InferenceEngine` (through `llama-cpp-2`), and `LlamaSettings` (GPU
  layers, context window of 4096 tokens by default). It starts the
  backend once per process, builds the prompt from the GGUF chat
  template, streams valid UTF-8 even when a character spans two tokens,
  stops on end of generation, `max_tokens`, full context or
  cancellation, refuses a conversation longer than the context window,
  and checks the model file before loading it.
- Cargo features `cuda` and `vulkan` on `libria-llama`; CPU by default.

#### Domain and use cases

- `libria-domain`, validated at construction: `Conversation`
  (turn-taking: no user message while a reply is in progress; replies end
  complete or interrupted), `Message` and `Role`, `GenerationParams`
  (temperature, top_p, max_tokens, seed, with documented ranges and
  defaults), `ModelDescriptor` and `ModelFormat` (GGUF), and the
  `DomainError` enum.
- `libria-application`: the `InferenceEngine` port (synchronous model
  loading and streamed generation, cancelled between chunks by the
  caller's sink) with the `InferenceError` enum, including
  `MissingChatTemplate` and `UnsupportedChatTemplate`.
- Use cases `load_model` and `send_message`: the reply is streamed to the
  caller, kept as interrupted when cancelled or when the engine fails,
  and the conversation always ends ready for the next message;
  `ApplicationError`, including `EmptyReply` for a reply with no text.
- `FakeEngine` (scripted chunks, optional failures, recorded calls, can
  require a loaded model) behind the `test-support` feature.

#### Project and tooling

- Cargo workspace with shared package metadata and lints (no
  `unwrap`/`expect`/`panic` outside tests, documented public items),
  pinned stable toolchain, dual MIT / Apache-2.0 licence.
- `just ci`: rustfmt, clippy with warnings as errors, Rust tests, the
  frontend's type check, Vitest tests and build, and cargo-deny. It
  builds the CPU version only.
- `just dev` starts the app, `just build` makes the release executable
  (`target/release/libria`, no installer yet), and `just test-model`
  runs the ignored tests that need a real model (`LIBRIA_TEST_MODEL`;
  Qwen2.5-0.5B-Instruct suggested).
- Frontend tests with Vitest, Testing Library and jsdom; the screen's
  state (`ChatSession`) reaches Tauri only through the `Backend`
  interface, faked in tests by `FakeBackend`.
- Licences allowed by cargo-deny, each with its reason in `deny.toml`:
  `Unicode-3.0`, `BSD-3-Clause`, `ISC`, `Zlib`,
  `Apache-2.0 WITH LLVM-exception`, and `MPL-2.0` for five named crates
  only (Servo's CSS crates and option-ext).

### Known limitations

- One conversation, kept in memory only, and no "new conversation"
  action: once the conversation fills the context window, every message
  is refused as too long until the app restarts.
- A reply cut short by `max_tokens` or by a full context window is
  recorded as complete, not as interrupted.
- Models of an architecture unknown to the bundled llama.cpp (from
  `llama-cpp-2` 0.1.161), such as LFM3, fail to load as an engine
  failure; the log names the architecture.
- Models whose chat format llama.cpp's built-in template engine does not
  recognise, such as Gemma 4, are refused with
  `unsupported_chat_template`: the Jinja template stored in the file is
  not run.
- The desktop app runs the model on the CPU only.
- Generation settings use their defaults and cannot be changed.
- No installer; tested on Arch Linux only.

[Unreleased]: https://github.com/CYDER77/libria/compare/v0.4.0...HEAD
[0.4.0]: https://github.com/CYDER77/libria/compare/v0.3.0...v0.4.0
[0.3.0]: https://github.com/CYDER77/libria/compare/v0.2.0...v0.3.0
[0.2.0]: https://github.com/CYDER77/libria/compare/v0.1.0...v0.2.0
[0.1.0]: https://github.com/CYDER77/libria/releases/tag/v0.1.0
