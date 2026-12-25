# Releasing LibrIA

Every release goes through the checklist below, then the manual test
script on the built app: `just dev` does not apply the window's Content
Security Policy, the built app does.

## Checklist

1. **Changelog.** In `CHANGELOG.md`, turn `[Unreleased]` into the new
   version and today's date, with a one-line summary and the release's
   known limitations, and update the links at the bottom.
2. **Version.** Set `version` in the workspace's `Cargo.toml`, then in
   `apps/desktop/package.json` and the two `version` fields at the top of
   `apps/desktop/package-lock.json`. Tauri reads the version from
   `Cargo.toml`; `src-tauri/tests/version.rs` fails when the npm files
   differ.
3. **README.** Update the status line and the known limitations.
4. **Checks.** `just ci`, then `just test-model` with `LIBRIA_TEST_MODEL`
   set (see `crates/libria-llama-server/README.md`), `just test-safetensors`
   with `LIBRIA_TEST_SAFETENSORS_MODEL` set (see
   `crates/libria-candle/README.md`), `just test-both-formats` with both,
   `just test-families` with `LIBRIA_TEST_SAFETENSORS_FAMILIES` set (same
   README), and `just test-thinking` with `LIBRIA_TEST_THINKING_MODEL` set to a GGUF
   model that thinks, once with an ordinary one (Qwen3.8) and once with Muse
   Glimmer, whose reasoning ends by a workaround.
5. **Build.** `just build`, then run the manual test script below on
   `target/release/libria`.
6. **Tag.** Commit, then `git tag -a vX.Y.Z -m "LibrIA X.Y.Z"`, and push
   the commit with its tag (`git push --follow-tags`).

## Manual test script

Run it on Linux with a data folder of its own, so that your own
conversations and models are not touched, and the small model of the
README (Qwen2.5-0.5B-Instruct: `Q4_K_M`, about 490 MB to download, and
its safetensors version, about 1 GB):

```sh
export XDG_DATA_HOME=$(mktemp -d)
./target/release/libria
```

The app's files are then in `$XDG_DATA_HOME/org.libria.desktop`. Each
step says what to do, then what to see. Steps 3 to 7, 16 to 18 and 21 need
the network; "the network check" means running, from another
terminal, `ss -tnp | grep -i -e libria -e webkit`, which lists the app's
open connections, and "the memory check" means running
`ps -o rss= -C libria | awk '{print int($1/1024) " MiB"}'`, which gives
the memory the app's process takes. GGUF models run in a process of
their own, llama-server: "the server check" means running
`ps -o pid,rss,args -C llama-server`, which lists those running.

1. **First start, offline by default.** The window opens on "Choose a
   model to begin"; the sidebar says "No conversations yet". The
   terminal shows no error. The network check shows nothing.
2. **My models first.** Click "Choose a model…": the models screen opens
   on My models, which says "No model yet". The network check still
   shows nothing.
3. **Discover.** Open the Discover tab: the most downloaded
   repositories appear, in all formats, with their author, downloads,
   licence and formats. Choose the GGUF format: the results change at
   once. Search `qwen2.5-0.5b-instruct`; the results change once you
   stop typing.
   Open `Qwen/Qwen2.5-0.5B-Instruct-GGUF`: its files are listed, smallest
   first, with their quantization, size and a memory hint ("Fits in
   memory", "Tight" or "Too large").
4. **Licence, then download.** Click Download beside the `Q4_K_M` file:
   a dialog shows the licence (apache-2.0) and a link to the model page;
   its Download button stays disabled until the box is ticked. Tick it
   and download: the row, My models and the top bar ("↓ 12 %") follow
   the progress, with the speed and the time left.
5. **Pause and resume.** In My models, Pause: the row says "Paused" and
   keeps its percentage. Resume: it goes on from there, not from zero,
   within a second. Pause and Resume again in quick succession: each
   takes effect within a second, and the download never stays
   "Waiting".
6. **Close during a download.** While it downloads, close the window:
   the app exits at once. (On a fast connection, take the larger `f16`
   file for this step.) A `.part` file, and its `.part.state`, are in
   `$XDG_DATA_HOME/org.libria.desktop/models/Qwen/Qwen2.5-0.5B-Instruct-GGUF/`.
   Start the app again: the network check shows nothing, and the top
   bar's download indicator, or My models, shows the download "Paused"
   at the percentage it had reached. Resume: it goes on from there within
   a few seconds and completes; the model appears in My models with its
   size, origin and licence, and the `.part` and `.part.state` files are
   gone.
7. **Cancel.** Start the download of another file of the repository,
   then cancel it in My models: its row disappears at once, and so does
   its `.part` file.
8. **Model.** In My models, click Use beside the downloaded model: the
   chat comes back, a loading line, then its file name in the top bar
   and "The model is ready". The server check lists one process.
9. **Reply.** Send "Give me a Markdown list of three fruits, then a
   Python hello world." The reply streams in; the list and the code
   block are rendered, the block names its language, and its Copy
   button puts the code on the clipboard. Enter sends, Shift+Enter
   starts a new line.
10. **Stop.** Ask for a long story. While it is written, scroll up
    slowly, a few lines with the touchpad: the conversation stays where
    you are, and new words no longer bring it down. Scroll back down to
    the end: it follows the reply again; scroll on past its end: it
    stops there, with one scrollbar, and the message field stays at the
    bottom of the window. Press Stop (or Escape): the text so far stays,
    marked "Stopped before the end".
11. **Untrusted text.** Ask for "a Markdown link to https://example.org"
    and click it: it opens in the default browser, not in the window.
    Ask the model to repeat `<img src=x onerror=alert(1)>` exactly: it
    shows as text, and nothing pops up.
12. **Conversations.** Ctrl+N starts a new conversation; send a message.
    Both are listed under "Today", the latest first, each titled after
    its first message.
13. **Queue.** In one conversation ask for a long story; while it is
    written, open the other and send a message. Its row says "Waiting",
    then "Writing…" once the story ends. Back in the first conversation,
    the story kept streaming meanwhile. "Change model" is disabled while
    a reply waits or is written.
14. **Rename and delete.** F2 (or a double click) turns a title into a
    field: Enter saves, Escape keeps the old title, a blank one is
    ignored. Delete asks first, with the focus on Cancel; deleting the
    conversation being answered says its reply will be stopped.
15. **Import and remove.** Copy the model elsewhere:
    `cp "$XDG_DATA_HOME"/org.libria.desktop/models/Qwen/Qwen2.5-0.5B-Instruct-GGUF/*.gguf "$XDG_DATA_HOME/copy.gguf"`.
    In My models, "Import a GGUF file…" a file that is not a model (any
    text file): "This is neither a GGUF file nor the folder of a
    safetensors model." Import `copy.gguf`: it is listed as imported from
    its folder. Remove it: the confirmation says the file stays where it
    is, and it does. Import a vision projector (an `mmproj-….gguf` file):
    "This file goes with a model…", and it is not listed. The model in use says "In use" and cannot be
    removed.
16. **Safetensors in Discover.** Choose the Safetensors format: the
    results change at once, each with its architecture. Search
    `smollm2-360m-instruct`: `HuggingFaceTB/SmolLM2-360M-Instruct` says
    "llama: not supported yet". Search `qwen2.5-72b-instruct` and open
    `Qwen/Qwen2.5-72B-Instruct`: one choice, named after the repository,
    marked unquantized and "Too large", with a warning giving the memory
    it needs; Download shows that warning again in the licence dialog.
    Cancel it.
17. **GGUF marks in Discover.** Choose the GGUF format. Search
    `minimax-h3`: `unsloth/MiniMax-H3-GGUF`, a video model, is not
    listed; `realrebelai/MiniMax-H3_GGUFs`, filed under no task, is, and
    says "wan: not supported yet"; open it: each file warns that this
    version does not know the wan architecture, and Download repeats it in
    the licence dialog. Cancel it. Search `embeddinggemma`:
    `ggml-org/embeddinggemma-300M-GGUF` says "gemma-embedding: not a
    chat model". Search `qwen2.5-0.5b-instruct`:
    `Qwen/Qwen2.5-0.5B-Instruct-GGUF` is not marked, and names "qwen2".
    In French, the marks read "pas encore prise en charge" and "pas un
    modèle de conversation".
18. **A safetensors download.** Search `qwen2.5-0.5b-instruct`, open
    `Qwen/Qwen2.5-0.5B-Instruct` and download its one choice (about
    1 GB): its progress counts all its files. Once complete, My models
    lists `Qwen2.5-0.5B-Instruct`, in the Safetensors format, and
    `$XDG_DATA_HOME/org.libria.desktop/models/Qwen/Qwen2.5-0.5B-Instruct/`
    holds `model.safetensors`, `config.json`, `generation_config.json`,
    `tokenizer.json` and `tokenizer_config.json`, and nothing else: no
    README, no `.part` file.
19. **One model in memory.** Use the GGUF model, send a message, and
    note the memory check (G); the server check lists one process. Use the
    safetensors model: "The model is ready", and a message gets its reply,
    more slowly; the memory check gives about G + 1 GB, and the server
    check lists nothing: the GGUF model was freed. Use the GGUF model
    again: about G again, within 150 MB, and one server. Switch twice
    more: the readings do not grow, and there is never more than one
    server.
20. **A refused model leaves the one before.** Make a copy of the
    safetensors model without its tokenizer:
    `cp -r "$XDG_DATA_HOME"/org.libria.desktop/models/Qwen/Qwen2.5-0.5B-Instruct "$XDG_DATA_HOME/broken" && rm "$XDG_DATA_HOME/broken/tokenizer.json"`.
    With the GGUF model in use, "Import a safetensors folder…" `broken`,
    then Use it: "The file tokenizer.json is missing from this model's
    folder…", and the top bar still names the GGUF model, which answers a
    message. Remove `broken` from My models: the folder stays where it is.
    Then a failure of the engine itself: import a copy of the GGUF file, cut
    its end (`truncate -s -32 <copy>`) and Use it: "The model's file is
    damaged or incomplete…", with "Technical details" folded below. Unfold
    them: they name the engine and its last lines, no folder of yours, and
    Copy puts them on the clipboard. The top bar says no model is loaded.
21. **Pause, then cancel at once.** Download the safetensors model of
    `Qwen/Qwen2.5-1.5B-Instruct` (about 3 GB). Once it has started, click
    Pause, then Cancel straight away. Its row disappears; within a
    second, `ls "$XDG_DATA_HOME"/org.libria.desktop/models/Qwen/Qwen2.5-1.5B-Instruct/`
    lists no file (or the folder is gone), and the model never appears
    in My models.
22. **Window.** Switch EN/FR: every text changes, on the models screen
    too. Switch the system between light and dark: the theme follows.
    Narrow the window below 760 px: the sidebar opens over the
    conversation and closes with Escape. The window cannot be narrower
    than 400 px.
23. **Restart.** Close the window and start the app again (same
    `XDG_DATA_HOME`): the conversations are listed and the one open last
    is shown; the model must be chosen again with Use in My models.
24. **Close during a reply.** Ask for a long story and close the window
    while it is written. The app exits within about 2 seconds. The server check lists nothing. Start it
    again: the story so far is there, marked "Stopped before the end".
    In the data folder, `libria.db` is alone: no `libria.db-wal`, no
    `libria.db-shm`.
25. **Kill during a reply.** Ask for a long story, then from another
    terminal run `pkill -9 -f target/release/libria`. The server check
    lists nothing. Start the app again: every conversation is there, the last message has no reply,
    and a new message gets one.
26. **No token of yours.** Close the app and start it with a token in
    its environment:
    `HF_TOKEN=hf_not_yours RUST_LOG=warn,hf_hub=debug ./target/release/libria`.
    The terminal says `implicit token disabled via
    HF_HUB_DISABLE_IMPLICIT_TOKEN`. (Hugging Face accepts an invalid
    token on public models, so a working Discover would prove nothing;
    `crates/libria-hub/tests/privacy.rs` checks that no token is sent.)
27. **A token given in Settings.** Start the app again and open, in
    Discover, a GGUF model with restricted access
    (`google/gemma-3-1b-it-qat-q4_0-gguf`): it says that a token is missing,
    before any download, and leads to Settings. Give it a read-only token of
    an account that accepted the terms: Settings shows the account's name,
    and the model now downloads. `grep -r` finds the token's text nowhere in
    `$XDG_DATA_HOME`. Delete the token in Settings: the system's keychain
    manager (Seahorse, for GNOME) no longer shows LibrIA's entry.
28. **Damaged database.** Close the app, then replace the database:
    `printf 'not a database' > "$XDG_DATA_HOME/org.libria.desktop/libria.db"`.
    Start the app: the window says "LibrIA cannot open its
    conversations", with the file's path and what to do, in the system's
    language; the terminal says why. The file is left as it was.
29. **Clean up.** `rm -rf "$XDG_DATA_HOME"`.

Development builds (`just dev`) keep their conversations in
`libria-dev.db`, so trying them never touches the built app's
`libria.db`.
