# LibrIA desktop app

The Tauri v2 shell that puts the use cases in a window. The frontend is
Svelte 5 + TypeScript built by Vite (no SvelteKit); the Rust side lives in
`src-tauri/` (crate `libria-desktop`, executable `libria`).

The window holds the chat screen: hold several conversations with a
GGUF or safetensors model, listed in a sidebar; stop a reply, rename or delete a
conversation. In its place, the models screen finds models on Hugging
Face, downloads them (the chat goes on meanwhile), and lists, loads,
imports and removes the models on the computer. Replies are rendered as Markdown; the UI speaks
English and French and follows the system's light or dark theme.

## Running it

```sh
just dev   # from the repository root
```

It installs the npm packages if needed (`npm ci`), starts Vite on port
1420, builds the Rust side and opens the window. The model runs on the
CPU; GPU builds of the desktop app are not wired yet.

```sh
just build   # release build: target/release/libria, no installer yet
```

The release build embeds the frontend and applies the window's Content
Security Policy, which `just dev` does not (see [Untrusted
replies](#untrusted-replies)).

Prerequisites, in addition to those of the repository README: Node.js
with npm, and the system libraries of Tauri. On Arch Linux:

```sh
sudo pacman -S --needed nodejs npm webkit2gtk-4.1 base-devel curl wget file \
  openssl appmenu-gtk-module libappindicator-gtk3 librsvg xdotool
```

## How it works

```
Svelte page ──invoke──▶ Tauri command ──request──▶ coordinator thread ──job──▶ engine thread
     ▲                  (commands.rs)   (channel)  (conversations,     (channel) (inference
     │                        │                     library, queues)             engine)
     │                        │                          │ job ▲ progress, end
     │                        │                          ▼     │
     │                        │                     transfer thread (downloader)
     │                        └──▶ Catalogue, on the blocking pool (search, list and check files)
     ├──── Channel<String>: the reply's chunks, in order, to the message that asked ◀── engine
     └──── events: "generation-state", "downloads", "library" ◀── coordinator
```

- **Three threads** (`ChatWorker`, in `worker.rs`). The *coordinator*
  thread owns the conversations (a repository, a clock and an id
  generator, through which the use cases create, load and save them),
  the library of model files, the list of downloads kept for the next
  start, the generation queue and the download queue of
  `libria-application`. The *engine* thread owns the inference
  engines, in `libria-application`'s engine registry (llama.cpp's server
  for GGUF models, candle for safetensors models; `engines` in
  `system.rs`), and only loads models and writes replies. The server is a
  process of its own ([ADR 0002](../../docs/adr/0002-gguf-engine-llama-server.md)),
  which ends with the model it runs, or with the app. The *transfer*
  thread owns a downloader and only fetches files, one at a time; the
  coordinator keeps a second downloader on the same folder, to measure
  and delete what downloads left. The repository and the
  library are the SQLite store of `libria-store` (see [Where
  conversations and models are
  kept](#where-conversations-and-models-are-kept)), the clock and ids
  are real (`system.rs`). Commands post requests to the coordinator
  over a channel and wait for its answer on Tauri's thread pool for
  blocking work, so the window never freezes.
- **The coordinator always answers.** Listing, opening, renaming,
  deleting, sending and stopping are answered at once, even while the
  engine reads a long conversation or loads a model.
- **One reply at a time, first asked first written.** A message sent
  while another conversation's reply is written waits in the queue; its
  conversation is `queued`, then `generating`, then `idle` again, and
  every change is pushed to the page as a `generation-state` event. The
  user's message is saved as soon as it is sent, before its reply waits.
  A second message in a conversation that already waits for a reply is
  refused as `busy`.
- **Stopping.** `stop_generation` withdraws a reply that still waits (the
  message stays, with no reply), or asks the one being written to stop:
  the engine checks between two chunks, and the text so far is kept as
  an interrupted reply. Neither touches the other conversations.
- **Thinking.** A model's reasoning reaches the page apart from its answer.
  `end_reasoning` asks the reply being written for its answer, and
  `set_thinking` changes a conversation's choice (whether the model thinks,
  how hard, how long at most) for its next replies; the
  page offers each only when `load_model` said the model obeys. A reply cut
  by its length goes on, in the same message, with `continue_reply`, which
  waits its turn like a message.
- **Trying again.** A last message without an answer (an empty reply, an
  engine that failed or was stopped before its first word) is asked again
  with `retry_reply`, without being sent twice; the new reply takes the
  place of a reasoning that led to no answer. The page offers it under that
  message, after a restart too.
- **The catalogue** (`Catalogue`, in `catalogue.rs`) searches Hugging
  Face and lists a repository's files on Tauri's thread pool for
  blocking work, never on the coordinator: the network may take seconds.
  Each repository and each file comes with a verdict, the domain's: usable,
  usable with warnings, unusable with its reason, or not judged when the hub
  does not say enough. It is judged by the description of the engine that
  would run it (`Engines`), against the computer's whole memory; each file
  also says whether it fits in the memory to spare when the list is made
  (`sysinfo`, in `system.rs`), and how many bytes an earlier download left
  of it. `check_model_file` reads the header of the one file the user
  chose, when it may tell more (`worthChecking`): its verdict is "not judged",
  or its name says it is coarse. A few megabytes, 32 MiB at most.
- **The user's Hugging Face account** (`Account`, in `account.rs`) saves,
  checks and deletes the token of the settings screen, on the same thread
  pool. Hugging Face is asked first, and only a token it accepts is kept, in
  the system's keychain ([libria-keychain](../../crates/libria-keychain/README.md)),
  under "LibrIA", or "LibrIA (development)" for a debug build. The page gives
  the token once and never gets it back: only the account's name. The keychain
  is read when the settings open, or when a gated repository is met; Hugging
  Face is sent the token only for such a repository.
- **Online only when asked.** One Hugging Face client (`HubClient`),
  shared by the catalogue and the downloaders, is set up at start-up but
  sends nothing until the user opens Discover or resumes a download.
  `main.rs` first sets the variables `startup_environment` gives
  (`system.rs`): `libria_hub::PRIVATE_ENVIRONMENT`, so that
  `hf-hub` sends no token of a Hugging Face login made with other tools
  and `hf-xet` reports no statistics, and `RAYON_NUM_THREADS`, one per
  physical core unless already set, without which candle writes at half
  speed. These libraries read these settings only from
  the environment, which can be changed safely only before any thread
  starts.
- **Downloads** go one at a time, first asked first fetched; each one is
  `queued`, `downloading`, `paused`, `failed` or `refused`. The transfer
  thread checks a GGUF file's header as soon as its first bytes hold it:
  when the model cannot be run on this computer, the download stops
  (`refused`, with its reason) and what arrived is deleted. The thread
  reports the progress at most four times a second (`pacing.rs`), and
  the coordinator pushes the whole list to the page as the `downloads`
  event after each change. Pausing keeps the partial file, which
  resuming continues; cancelling deletes it, even when the transfer
  had just stopped (paused, failed or complete) as the cancel came: the
  coordinator then deletes its files, and the model does not enter the
  library. A complete file whose
  SHA-256 is the catalogue's enters the library, with its repository's
  licence, and the page hears the `library` event. The list is kept in
  `libria.db` (table `downloads`) each time a download is asked for or
  leaves it; at the next start the coordinator puts every download back,
  `paused`, with the bytes its partial file holds, before it answers any
  request. None restarts by itself: only the user's Resume goes online.
  Closing the app does not wait for a download; what arrived stays in
  its `.part` file. A panic in the transfer fails only its download, as
  `internal`.
- **Choosing a model.** `load_model` loads a model of the library, named
  by its path; a path that is not in the library is refused as
  `model_not_in_library`. A file or folder the user picks is first
  imported into the library (`import_model`): it stays where it is, once
  checked to start like a GGUF file, or to hold a safetensors model
  (`config.json` and its weights), `unsupported_format` otherwise.
- **Removing a model** (`remove_model`) deletes a downloaded model's
  files, then its folder once empty, never an imported one's, and is
  refused as `model_loaded` for the model loaded or loading.
- **Changing model.** `load_model` is refused as `model_in_use` while a
  reply is queued or being written, and as `busy` while another model
  loads. A message sent during a load waits for it. A model of another
  format is loaded once the model before is freed; a refused load
  leaves no model loaded, not even the one before.
- **Renaming and deleting** work at any time. A reply being written is
  added to the conversation as it is stored when the reply ends, so a
  new title is kept; deleting a conversation withdraws its reply, or
  stops it and drops it.
- **A panic in the engine** stops the engine thread; every request then
  fails with `engine_stopped` until the app restarts.
- **Closing the app.** Once the window is closed, Tauri ends the process
  at once (`App::run` never returns), without dropping what the threads
  own. So `lib.rs` waits for `RunEvent::Exit` and calls
  `ChatWorker::shut_down`: the coordinator withdraws the replies that
  wait, stops the one being written and records it as interrupted, then
  closes the database, which writes `libria.db-wal` back into `libria.db`
  and deletes it. It waits at most 2 seconds: before the first word of a
  long conversation the engine is still reading it and cannot be
  stopped, and that reply is then lost (its message is kept).
- **A crash or a kill loses only the reply being written.** The user's
  message is saved when it is sent, and a reply in one transaction when
  it ends; nothing is written in between. A conversation saved in the
  middle of a reply would load back without it, ready for the next
  message. `tests/crash.rs` kills the app in the middle of a reply and
  starts it again on the same file.
- **The logic is tested without a window**: `worker.rs`, `catalogue.rs`,
  `pacing.rs`, `error_code.rs`, `views.rs`, `logging.rs`, `startup.rs`
  and `system.rs` are plain Rust; the worker is tested with the
  application's fakes (`FakeEngine`, `FakeConversationRepository`,
  `FakeModelLibrary`, `FakeModelDownloader`, `FakeClock`,
  `FakeIdGenerator`), its downloads held piece by piece by the test, the
  catalogue with `FakeModelCatalog` and `FakeSystemMemory`, the
  start-up's tidying with
  `FakeModelLibrary` and `FakeModelDownloader`, and the log with a
  damaged GGUF file read by the real engine.
  `tests/real_model.rs` runs the worker with the real engine
  (`just test-model`); `tests/crash.rs` kills a copy of the test
  executable playing the app; `tests/window_security.rs` and
  `tests/version.rs` check `tauri.conf.json` and the version.

### Commands

A conversation is named by its id, a UUID in text form (`conversationId`);
a download by its `repository` ("owner/name") and its `file`, the path
of the model's main file in it.

| Command               | Arguments                                             | Resolves with                   |
|-----------------------|-------------------------------------------------------|---------------------------------|
| `startup_problem`     | none                                                  | `null`, or why the app opened without its conversations |
| `import_model`        | `path`: string, a file or folder chosen by the user   | a model of the library          |
| `load_model`          | `path`: string, of a model of the library             | what can be asked of its thinking, and its settings, once loaded |
| `list_models`         | none                                                  | the models of the library       |
| `remove_model`        | `path`: string, of a model of the library             | nothing                         |
| `search_models`       | `text`: string, `format`: `gguf`, `safetensors` or null, `after`: the previous page's `next` | a page of repositories |
| `list_model_files`    | `repository`: string                                  | the repository's models         |
| `gguf_versions`       | `repository`: string                                  | the few GGUF versions of its model, as in a search |
| `check_model_file`    | `file`: as for `start_download`                       | `{ verdict, quality }`, or null |
| `repository_page`     | `repository`: string                                  | the address of its page         |
| `account`             | none                                                  | `{ name, readsGated }`, or null without a token |
| `token_pages`         | none                                                  | `{ create, manage }`, addresses |
| `save_token`          | `token`: string, as pasted                            | the account, once accepted and kept |
| `check_token`         | none                                                  | the account, asked again, or null |
| `delete_token`        | none                                                  | nothing                         |
| `list_downloads`      | none                                                  | the downloads not ended         |
| `start_download`      | `file`: `{ repository, format, files, licence }`      | nothing, at once                |
| `pause_download`      | `repository`, `file`                                  | nothing, at once                |
| `resume_download`     | `repository`, `file`                                  | nothing, at once                |
| `cancel_download`     | `repository`, `file`                                  | nothing, at once                |
| `create_conversation` | `thinking`: `{ enabled, effort, limit }`              | a conversation                  |
| `list_conversations`  | none                                                  | summaries, most recent first    |
| `open_conversation`   | `conversationId`                                      | a conversation                  |
| `rename_conversation` | `conversationId`, `title`: string                     | nothing                         |
| `delete_conversation` | `conversationId`                                      | nothing                         |
| `send_message`        | `conversationId`, `text`: string, `onChunk`: Channel  | nothing, once the reply ends    |
| `continue_reply`      | `conversationId`, `onChunk`: Channel                  | nothing, once the reply ends    |
| `retry_reply`         | `conversationId`, `onChunk`: Channel                  | nothing, once the reply ends    |
| `end_reasoning`       | `conversationId`                                      | nothing, at once                |
| `set_thinking`        | `conversationId`, `thinking`: the same                | nothing                         |
| `stop_generation`     | `conversationId`                                      | nothing, at once                |

A conversation is `{ id, title, state, thinking, messages: [{ role, text,
reasoning, interruption }] }`, where `reasoning` is null when the model did
not think, and `interruption` is null, `{ kind: "stopped" }`, or `{ kind,
tokens }` with `kind` `max_tokens` or `full_context` for the limit that cut
the reply. Its `thinking` is `{ enabled, effort, limit }`, `effort` being
`low`, `medium` or `high`, and `limit` `short`, `medium` or `long`. `onChunk` receives `{ part, text }`, `part` being `reasoning` or
`answer`. What can be asked of a model's thinking is `{ canBeTurnedOff,
canBeEnded, efforts, limits: [{ limit, tokens }] }`, the last two empty when
there is nothing to choose; `load_model` gives it as `thinking`, beside `settings`: `{
contextTokens, trainedTokens, replyTokens, sampling: [{ setting, value,
source }] }`, `setting` being `temperature`, `top_k`, `top_p` or `min_p`, and
`source` `user`, `model` or `default`. A summary is `{ id, title, updatedAt, state }`, where
`title` is null until there is one, `updatedAt` counts milliseconds since
the Unix epoch, and `state` is `idle`, `queued` or `generating`. A
model of the library is `{ path, name, format, sizeBytes, addedAt,
missing, origin }`, `name` being its file's or folder's, `format` `gguf`
or `safetensors`, and `origin` either `{ kind: "downloaded", repository,
file, licence }` or `{ kind: "imported" }`. A page of repositories is `{
models: [{ repository, author, name, licence, downloads, gated, offers,
pageUrl }], next }`, `offers` holding `{ format, architecture, verdict }`
for each format. A verdict is `{ kind: "usable", warnings }` (`warnings`
being some of `very_coarse_quantization`, `coarse_quantization`,
`reasoning_model` and `tight_memory`), `{ kind: "unusable", reason }` or `{ kind:
"not_judged" }`, and a reason `{ code, name, neededBytes, availableBytes
}`: an error code below, what it names (an architecture, a file, a
type) and the memory it lacks, each null when there is none. A
repository's models are `{ availableMemory,
files: [{ name, format, sizeBytes, quantization, quality,
memoryFit, memoryNeeded, partialBytes, verdict, worthChecking, files }],
suggestion, setAside: [{ name, sizeBytes, reason }] }`, `quality` being
`very_coarse`, `coarse`, `balanced`, `fine`, `unquantized` or null when the
name does not tell, `suggestion` `{ kind: "model", name }`, `{ kind:
"none_fits", wantedMemory }` or `{ kind: "not_known" }`, `setAside` being the files that make no
model LibrIA can download (companions, models without all their files), `memoryFit`
`fits`, `tight`, `too_large` or null when the memory is unknown, and
`files` the model's files, `{ name, sizeBytes, checksum: { kind:
"sha256" | "git_blob_sha1", hex } }`, which `start_download` sends
back. A download is `{ repository, file, format, fileCount, sizeBytes,
downloadedBytes, licence, state, failure, refusal }`, `failure` being `{
code, neededBytes, availableBytes, retryAfterSeconds }` once it failed,
and `refusal` the reason once it was `refused`.
A start-up problem is `{ problem, path }`, where `problem` is
`data_folder` or `database` and `path` the folder or file concerned; no
other command works then. `src/lib/api.ts` wraps the commands with
types.

### Events

`generation-state`, with the payload `{ conversationId, state }`, is sent
each time a conversation's state changes; `downloads`, with every
download not ended, each time one starts, moves on, stops or ends;
`library`, with no payload, each time a download adds a model to the
library; `context-use`, with `{ conversationId, tokens, window, nearlyFull }`,
before the model reads a conversation and after its reply, `nearlyFull` once a
full reply may no longer fit. `onGenerationStateChange`, `onDownloadsChange`,
`onLibraryChange` and `onContextUse` in `src/lib/api.ts` listen to them.

### Errors

A failed command rejects with a stable code, never a text: `empty_message`,
`invalid_model_path`, `model_not_found`, `unsupported_format`,
`no_model_loaded`, `context_too_long`, `missing_chat_template`,
`unsupported_chat_template`, `incomplete_model`, `damaged_file`, `companion_file`, `not_chat_model`, `missing_model_file`,
`unsupported_architecture`, `unsupported_quantization`,
`not_enough_memory`, `empty_reply`, `busy`, `model_in_use`,
`conversation_not_found`, `storage_failure`, `model_not_in_library`,
`library_failure`, `empty_title`, `title_too_long`, `engine_failure`,
`engine_stopped`, `model_loaded`, `offline`, `timed_out`,
`rate_limited`, `repository_not_found`, `remote_file_not_found`,
`token_missing`, `token_refused`, `terms_not_accepted`, `invalid_token`,
`keychain_unavailable`, `keychain_locked`, `keychain_failure`,
`catalogue_unavailable`, `network_failure`,
`download_storage_failure`, `not_enough_disk_space`,
`checksum_mismatch`, `internal`. The UI translates each one. The list
lives in `src-tauri/src/error_code.rs` and is mirrored by hand in
`src/lib/api.ts`; a test in `error_code.rs` fails when the two lists
differ. Details of an `engine_failure`, a `storage_failure`, a
`library_failure`, a `catalogue_unavailable`, a `network_failure` and a
`download_storage_failure` are written to the log. A failed download
carries the numbers some messages need: the space needed and left, and
how long Hugging Face asked to wait.

### Where conversations and models are kept

In `libria.db`, a SQLite file in the user's data folder, which Tauri
finds from the app's identifier (`org.libria.desktop`):

| System  | File                                                         |
|---------|--------------------------------------------------------------|
| Linux   | `~/.local/share/org.libria.desktop/libria.db`                |
| macOS   | `~/Library/Application Support/org.libria.desktop/libria.db` |
| Windows | `%APPDATA%\org.libria.desktop\libria.db`                     |

Development (debug) builds, as `just dev` makes, use `libria-dev.db` in
the same folder instead, so that trying a newer schema never makes the
built app refuse its own conversations.

`src-tauri/src/startup.rs` makes the folder and opens the file before
the window opens. When that fails (a damaged file, one made by a newer
version of LibrIA, a folder that cannot be made), the window opens all
the same and says what could not be opened, where, and what to do; the
log says why. Only a failure of Tauri itself leaves no window, and then
only the log.

The library of models lives in the same file, tables `models` and
`model_files`: the files and folders the user imported, where they are,
and those LibrIA downloaded, into `models/` in the same folder
(`models-dev/` for development builds), a safetensors model in a folder
`models/<owner>/<name>/`. The downloads not ended are kept there too,
tables `downloads` and `download_files`.
Before the window opens, `startup.rs` also tidies the library: a model
whose file is gone (deleted, moved, on a drive not plugged in) is marked
missing, and kept; a partial download (`.part`) of the models folder not
written to for three days is deleted, and its download forgotten. A failure there is only
logged, at the warning level; each deleted download is logged at the
info level. Removing a model deletes a downloaded model's files, never
an imported one's.

While the app runs, recent changes sit in `libria.db-wal` beside the
file (SQLite's write-ahead log); closing the app writes them back. To
copy the conversations, copy the file with the app closed, or the three
files together. The file can be inspected with any SQLite tool; deleting
it (app closed, together with `libria.db-wal` and `libria.db-shm` if
present) starts over with no conversation.

### Log

`src-tauri/src/logging.rs` sends the log to the standard error output
through `tracing`. llama-server's own messages arrive there too, under the
name `llama_server`, since `libria-llama-server` forwards them; that is
where the real reason a model failed to load is found. Only warnings and
errors are kept by default; `RUST_LOG` asks for more, for example
`RUST_LOG=info just dev`.

### The GGUF engine

`server_program` (`system.rs`) says which llama-server runs GGUF models:
the one `just fetch-engine` installed in the repository's
`engines/installed`, whose path is compiled into the app. `just dev` and
`just build` install it when it is missing or older than its pin. The
usual variant is Vulkan (Metal on macOS), which runs on the processor when
there is no GPU; `LIBRIA_ENGINE=cpu` picks another one, once installed
(`just fetch-engine cpu`). Without a server the app opens all the same, the
log says what to run, and only loading a GGUF model fails.

This is a workaround until the installers carry the server (milestone 5): a
built app runs GGUF models only where the repository it was built from still
is.

### The frontend

```
src/
  App.svelte               the window: top bar, then the chat, the models
                           screen or the settings, and the confirmation
                           dialogs
  main.ts                  mounts App with the real backend
  styles/theme.css         colours (light and dark), fonts, focus ring
  lib/
    api.ts                 typed commands, error codes, tauriBackend
    backend.ts             Backend: what the screen asks of the system
    chat/session.svelte.ts ChatSession: the screen's state and actions
    chat/grouping.ts       the list cut into today, yesterday, earlier
    account/account.svelte.ts  AccountSession: the user's Hugging Face token
    account/access.ts      where to get the access a repository refuses
    models/models.svelte.ts    ModelsSession: the library and the downloads
    models/catalogue.svelte.ts CatalogueSearch: Discover's search and repository
    models/format.ts       sizes, speeds, durations, counts, per language
    models/rate.ts         a download's speed and time left
    models/failure.ts      why a download failed, with its numbers
    models/verdict.ts      a verdict in words: its reason, its warnings
    layout.svelte.ts       whether the sidebar shows, on any width
    shortcuts.ts           the keyboard shortcuts
    storage.ts             what the page remembers between two runs
    markdown.ts            Markdown to safe HTML
    autoscroll.ts          the auto-scroll rule
    i18n/                  texts in English and French
    components/            TopBar, Brand, Logo, LanguageSwitch, Sidebar,
                           ConversationItem, ConfirmDialog,
                           ModelEmptyState, MessageList, MessageItem,
                           Reasoning, Markdown, ErrorBanner, Composer,
                           StartupProblem, ModelsView, MyModels,
                           DownloadRow, Discover, RepositoryView,
                           LicenceDialog, SettingsView, AccessRemedy
    testing/               FakeBackend, a fake matchMedia, test setup
```

- **Without its conversations.** `ChatSession` first asks the worker
  whether the app opened without them (`startup_problem`); if so, the
  window shows only why, where and what to do (`StartupProblem`), with
  the language switch, and nothing else is asked of the worker.
- **Components hold no rule.** `ChatSession` decides what happens (load,
  list, open, send, stream, stop, rename, delete, errors); it reaches
  Tauri only through the `Backend` interface, so it is tested with
  `FakeBackend`, which plays the worker and its queue, without a window.
  `tauriBackend` (in `api.ts`) only forwards to Tauri and is not
  unit-tested.
- **The worker is the reference.** The list is read from it at start,
  after each action and on each `generation-state` event, in its order
  (the most recently updated first); the page only cuts it into today,
  yesterday and earlier, by the local calendar. A conversation is read
  from the worker each time it is opened, and again once its reply ends.
  The page adds only what the worker cannot give back: the reply being
  streamed, and why the last reply failed.
- **Replies go on in the background.** Each conversation shown keeps its
  own messages on the page, so a reply streams into its conversation
  while another is on screen, and is there when the user comes back.
  Each row shows whether its reply waits (`queued`) or is being written
  (`generating`); a waiting reply says so in place of "LibrIA is
  writing…".
- **New conversation** (button, or Ctrl+N, ⌘N on macOS) shows an empty
  conversation; nothing is saved until its first message.
- **Rename in place**: the rename button, a double click or F2 turn the
  title into a field. Enter or leaving the field saves, Escape keeps the
  old title, and a blank title is ignored.
- **Delete** asks first, in a dialog whose focus starts on Cancel, and
  says when the reply in progress will be stopped.
- **The models screen** takes the place of the conversations. The
  model picker (the empty state's button, "Change model") opens it on
  My models, even while the library is empty: Discover goes online as
  it opens, so only the user opens it. The top bar's
  Models button opens it too, and its download indicator ("↓ 42 %", or
  "↓ !" after a failure) opens My models. "Back to conversations" or
  Escape goes back; downloads go on meanwhile.
- **Discover** searches once the user stops typing for 300 ms, in the
  format chosen (All formats, GGUF, Safetensors), and keeps only the
  latest answer; an empty field lists the most downloaded repositories.
  Only models that write text are listed: speech, image, video and
  embedding repositories are left out. Each shows its formats and
  architecture. One LibrIA can use in no format is greyed, with the
  reason (its architecture, missing files, restricted access…), and still
  opens; one the hub does not say enough of has a "Not checked" badge. A
  repository lists the models LibrIA can use, or may, smallest
  first: each GGUF file, a model split into several as one choice under the
  name of its first part, and its safetensors model as one choice named
  after the repository, with their format, quantization, how much of the
  model it keeps (from "Extremely compressed" to "Unquantized"), size, number
  of files, a hint against the free memory
  ("Fits in memory", "Tight", "Too large"), and what each can do now. One is
  marked "Suggested": the finest that fits; when none does, a sentence says
  how much memory the smallest wants.
  The warnings of a model's verdict (coarse quantization, reasoning
  model) are written under it, and an unquantized model too large for the
  free memory gets one with the memory it needs; a note
  says a safetensors model runs about four times slower than a
  quantized GGUF file. The files LibrIA cannot use come after, greyed,
  each with its reason: folded away when there are more than five, unless
  LibrIA can use nothing else in the repository.
- **Checked, then the licence.** Every download, resumed ones included,
  opens a dialog. When the hub did not say enough to judge the file, or its
  name says it is coarse, the
  dialog first checks it ("Checking the file…", a second or two): one that
  cannot be used shows its reason and only Close, one finer than its name
  loses its warning, there and in the list. A file still not judged
  (its header is too long, or could not be read) can be downloaded: the
  dialog says it will be checked as it arrives.
- **The licence** dialog shows the model (and the warnings above, again), the
  repository's licence and a link to its page,
  the reminder that LibrIA's licence does not cover models, and a box to
  tick before Download can be clicked.
- **Restricted access.** A gated repository is asked, as it opens, whether it
  lets the user in. If not, the reason takes the place of its models: no
  token or a token refused, with a button to the settings, or terms not
  accepted, with one to its page. When LibrIA could run none of its models
  anyway, that is said instead. A failed download has the same buttons. Once
  the token changes, Discover asks for the gated repositories again.
- **Settings** (top bar) takes the place of the conversations too, and goes
  back to the screen it was opened from. Its one section is the Hugging Face
  account: a field hidden like a password to paste a token, then "Connected
  as", with Check again and Delete the token. Opening it asks only the
  keychain, never Hugging Face.
- **My models** lists the downloads (progress, speed, time left, pause,
  resume, retry, cancel without confirmation; one stopped because the
  file cannot be used says why, and can only be removed) and the models on the
  computer: format, size, origin, licence, "In use", "Not found". Use
  loads a model and goes back to the chat; Remove asks first, saying
  whether its files will be deleted; Import adds a GGUF file, or a
  safetensors model's folder, without loading it.
- **Remembered between runs**, in the webview's local storage (not in
  `libria.db`): the conversation open last (`libria.lastConversation`),
  reopened at start if it still exists, and whether the sidebar is folded
  (`libria.sidebarCollapsed`). Clearing them loses nothing but these
  choices.
- **Narrow windows.** Below 760 px the sidebar is hidden and opens over
  the conversation; choosing a conversation, Escape or a click beside it
  closes it. The window cannot be narrower than 400 px.
- **Auto-scroll.** The list follows new text while the user stays at
  its bottom. The first move up, however small (a wheel turned up, a
  touchpad, a key), stops it: the direction of the move decides, not
  the distance to the bottom, so a slow scroll is never pulled back by a
  reply written faster. It follows again once the user comes back down
  within 48 px of the bottom, or sends a message.

### Untrusted replies

What the model writes is untrusted. `lib/markdown.ts` renders it with
markdown-it with raw HTML off (an HTML tag in a reply shows as text) and
then cleans the result with DOMPurify, the reference HTML sanitizer, HTML
profile only. Images and styles are removed, since they could make the
app fetch a remote URL; `![alt](url)` stays a plain link. A click on a
link never navigates the window: `http` and `https` links open in the
default browser, others do nothing.

Behind those two barriers, the built app sets a strict Content Security
Policy (`app.security.csp` in `src-tauri/tauri.conf.json`): scripts,
styles and every other resource may come only from the app's own files,
the page may connect only to the IPC channel of the Rust commands, and
plugins, frames, form submissions and `<base>` are refused. Even markup
that got past the sanitizer could then run no inline script and reach
nothing outside the app. `src-tauri/tests/window_security.rs` checks the
policy. Tauri injects it into the embedded page, so it applies to
`just build` only: `just dev` loads the page from Vite without it.

### Translations

Every visible text comes from `src/lib/i18n`: `en.ts` is the reference
and `fr.ts` must have the same shape, which the type check enforces.
`i18n.m` holds the texts of the current language; setting `i18n.locale`
switches every text at once, updates `<html lang>` and remembers the
choice in the webview's local storage. Without a stored choice, the
language comes from the system's preferred languages, English by
default.

### Theme

`src/styles/theme.css` defines every colour twice, light and dark, and
picks one with `prefers-color-scheme`. On Linux, Tauri reads the
desktop's colour-scheme setting (through the XDG portal) and passes it
on to the webview, so the dark theme follows GNOME's.

### Logo and icons

`app-icon.png` is the logo (1024 × 1024). After changing it, run
`npm run tauri icon` in this folder, which writes the icons of every system
in `src-tauri/icons`; keep only those `tauri.conf.json` lists. The page
shows the same icon (`Logo.svelte`), so nothing else is to change.

On Wayland, a window has no icon of its own: the desktop shows that of the
entry `linux/libria.desktop`, once `just install-launcher` has installed it.

### Tests

`npm test` (run by `just web` and `just ci`) runs the frontend tests with
Vitest, Testing Library and jsdom. They sit next to the code they test
(`*.test.ts`).

### Permissions

`src-tauri/capabilities/default.json` grants the window these
permissions: `dialog:allow-open`, to show the file picker;
`opener:allow-open-url` restricted to `http://*` and `https://*`, to open
links in the default browser (no other scheme, no other application);
`core:event:allow-listen` and `core:event:allow-unlisten`, to hear the
`generation-state`, `downloads` and `library` events (the page may not
send events). LibrIA's own
commands need no permission entry.

## Dependency versions

Tauri is held at 2.12 (Rust `tauri ~2.12.7`, npm `@tauri-apps/api` and
`@tauri-apps/cli` `~2.12`): tauri 2.13 moved to version 0.19 of the GTK
bindings, while `tauri-plugin-dialog` 2.8.4 still uses 0.18, and two
versions of a native library cannot be linked into one program. Move all
of them together once the plugin follows.
`tauri-plugin-opener` 2.7.3 needs only `tauri ^2.12`, so it does not
change this.
