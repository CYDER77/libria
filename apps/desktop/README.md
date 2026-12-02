# LibrIA desktop app

The Tauri v2 shell that puts the use cases in a window. The frontend is
Svelte 5 + TypeScript built by Vite (no SvelteKit); the Rust side lives in
`src-tauri/` (crate `libria-desktop`, executable `libria`).

The window holds one chat screen: choose a GGUF model, then hold several
conversations with it, listed in a sidebar; stop a reply, rename or
delete a conversation. Replies are rendered as Markdown; the UI speaks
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
     │                                              generation queue)            engine)
     ├──── Channel<String>: the reply's chunks, in order, to the message that asked ◀──┘
     └──── "generation-state" events: each conversation's state ◀── coordinator
```

- **Two threads** (`ChatWorker`, in `worker.rs`). The *coordinator*
  thread owns the conversations (a repository, a clock and an id
  generator, through which the use cases create, load and save them),
  the library of model files and the generation queue of
  `libria-application`. The *engine* thread owns the inference engine
  and only loads models and writes replies. The repository and the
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
- **Choosing a model.** The file the user picks is first imported into
  the library (`import_model`): it stays where it is, once checked to
  start like a GGUF file (`unsupported_format` otherwise). `load_model`
  then loads it, named by its path; a path that is not in the library
  is refused as `model_not_in_library`.
- **Changing model.** `load_model` is refused as `model_in_use` while a
  reply is queued or being written, and as `busy` while another model
  loads. A message sent during a load waits for it.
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
- **The logic is tested without a window**: `worker.rs`, `error_code.rs`,
  `views.rs`, `logging.rs`, `startup.rs` and `system.rs` are
  plain Rust; the worker is tested with the application's fakes
  (`FakeEngine`, `FakeConversationRepository`, `FakeModelLibrary`,
  `FakeClock`, `FakeIdGenerator`), the start-up's tidying with
  `FakeModelLibrary` and `FakeModelDownloader`, and the log with a
  damaged GGUF file read by the real engine.
  `tests/real_model.rs` runs the worker with the real engine
  (`just test-model`); `tests/crash.rs` kills a copy of the test
  executable playing the app; `tests/window_security.rs` and
  `tests/version.rs` check `tauri.conf.json` and the version.

### Commands

A conversation is named by its id, a UUID in text form (`conversationId`).

| Command               | Arguments                                             | Resolves with                   |
|-----------------------|-------------------------------------------------------|---------------------------------|
| `startup_problem`     | none                                                  | `null`, or why the app opened without its conversations |
| `import_model`        | `path`: string, a file chosen by the user             | a model of the library          |
| `load_model`          | `path`: string, of a model of the library             | nothing, once loaded            |
| `create_conversation` | none                                                  | a conversation                  |
| `list_conversations`  | none                                                  | summaries, most recent first    |
| `open_conversation`   | `conversationId`                                      | a conversation                  |
| `rename_conversation` | `conversationId`, `title`: string                     | nothing                         |
| `delete_conversation` | `conversationId`                                      | nothing                         |
| `send_message`        | `conversationId`, `text`: string, `onChunk`: Channel  | nothing, once the reply ends    |
| `stop_generation`     | `conversationId`                                      | nothing, at once                |

A conversation is `{ id, title, state, messages: [{ role, text,
interrupted }] }` and a summary `{ id, title, updatedAt, state }`, where
`title` is null until there is one, `updatedAt` counts milliseconds since
the Unix epoch, and `state` is `idle`, `queued` or `generating`. A
model of the library is `{ path, name }`, `name` being its file's.
A start-up problem is `{ problem, path }`, where `problem` is
`data_folder` or `database` and `path` the folder or file concerned; no
other command works then. `src/lib/api.ts` wraps the commands with
types.

### Events

`generation-state`, with the payload `{ conversationId, state }`, is sent
each time a conversation's state changes. `onGenerationStateChange` in
`src/lib/api.ts` listens to it.

### Errors

A failed command rejects with a stable code, never a text: `empty_message`,
`invalid_model_path`, `model_not_found`, `unsupported_format`,
`no_model_loaded`, `context_too_long`, `missing_chat_template`,
`unsupported_chat_template`, `empty_reply`, `busy`, `model_in_use`,
`conversation_not_found`, `storage_failure`, `model_not_in_library`,
`library_failure`, `empty_title`, `title_too_long`, `engine_failure`,
`engine_stopped`, `internal`. The UI translates each one. The list lives
in `src-tauri/src/error_code.rs` and is mirrored by hand in
`src/lib/api.ts`; a test in `error_code.rs` fails when the two lists
differ. Details of an `engine_failure`, a `storage_failure` and a
`library_failure` are written to the log.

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

The library of model files lives in the same file, table `models`: the
files the user imported, where they are, and those LibrIA downloaded,
into `models/` in the same folder (`models-dev/` for development
builds). Before the window opens, `startup.rs` also tidies the library:
a model whose file is gone (deleted, moved, on a drive not plugged in)
is marked missing, and kept; a partial download (`.part`) of the models
folder not written to for three days is deleted. A failure there is only
logged, at the warning level; each deleted download is logged at the
info level. No command lists or removes models yet; removing one will
delete a downloaded model's file, never an imported one's.

While the app runs, recent changes sit in `libria.db-wal` beside the
file (SQLite's write-ahead log); closing the app writes them back. To
copy the conversations, copy the file with the app closed, or the three
files together. The file can be inspected with any SQLite tool; deleting
it (app closed, together with `libria.db-wal` and `libria.db-shm` if
present) starts over with no conversation.

### Log

`src-tauri/src/logging.rs` sends the log to the standard error output
through `tracing`. llama.cpp's own messages arrive there too, since
`libria-llama` forwards them; that is where the real reason a model
failed to load is found ("bad GGUF version", "unknown model
architecture"…). Only warnings and errors are kept by default;
`RUST_LOG` asks for more, for example `RUST_LOG=info just dev`.

### The frontend

```
src/
  App.svelte               the screen: top bar, sidebar, conversation, field
  main.ts                  mounts App with the real backend
  styles/theme.css         colours (light and dark), fonts, focus ring
  lib/
    api.ts                 typed commands, error codes, tauriBackend
    backend.ts             Backend: what the screen asks of the system
    chat/session.svelte.ts ChatSession: the screen's state and actions
    chat/grouping.ts       the list cut into today, yesterday, earlier
    layout.svelte.ts       whether the sidebar shows, on any width
    shortcuts.ts           the keyboard shortcuts
    storage.ts             what the page remembers between two runs
    markdown.ts            Markdown to safe HTML
    autoscroll.ts          the auto-scroll rule
    i18n/                  texts in English and French
    components/            TopBar, LanguageSwitch, Sidebar,
                           ConversationItem, ConfirmDialog,
                           ModelEmptyState, MessageList, MessageItem,
                           Markdown, ErrorBanner, Composer,
                           StartupProblem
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
- **Remembered between runs**, in the webview's local storage (not in
  `libria.db`): the conversation open last (`libria.lastConversation`),
  reopened at start if it still exists, and whether the sidebar is folded
  (`libria.sidebarCollapsed`). Clearing them loses nothing but these
  choices.
- **Narrow windows.** Below 760 px the sidebar is hidden and opens over
  the conversation; choosing a conversation, Escape or a click beside it
  closes it. The window cannot be narrower than 400 px.
- **Auto-scroll.** The list follows new text while the user is within
  48 px of its bottom; once they scroll up, it stays still until they
  come back down or send a message.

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
`generation-state` event (the page may not send events). LibrIA's own
commands need no permission entry.

## Dependency versions

Tauri is held at 2.12 (Rust `tauri ~2.12.7`, npm `@tauri-apps/api` and
`@tauri-apps/cli` `~2.12`): tauri 2.13 moved to version 0.19 of the GTK
bindings, while `tauri-plugin-dialog` 2.8.4 still uses 0.18, and two
versions of a native library cannot be linked into one program. Move all
of them together once the plugin follows.
`tauri-plugin-opener` 2.7.3 needs only `tauri ^2.12`, so it does not
change this.
