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
   set (see `crates/libria-llama/README.md`).
5. **Build.** `just build`, then run the manual test script below on
   `target/release/libria`.
6. **Tag.** Commit, then `git tag -a vX.Y.Z -m "LibrIA X.Y.Z"`, and push
   the commit with its tag (`git push --follow-tags`).

## Manual test script

Run it on Linux with a data folder of its own, so that your own
conversations and models are not touched, and the small model of the
README (Qwen2.5-0.5B-Instruct, `Q4_K_M`, about 490 MB to download):

```sh
export XDG_DATA_HOME=$(mktemp -d)
./target/release/libria
```

The app's files are then in `$XDG_DATA_HOME/org.libria.desktop`. Each
step says what to do, then what to see. Steps 3 to 7 need the network;
"the network check" means running, from another
terminal, `ss -tnp | grep -i -e libria -e webkit`, which lists the app's
open connections.

1. **First start, offline by default.** The window opens on "Choose a
   model to begin"; the sidebar says "No conversations yet". The
   terminal shows no error. The network check shows nothing.
2. **My models first.** Click "Choose a model…": the models screen opens
   on My models, which says "No model yet". The network check still
   shows nothing.
3. **Discover.** Open the Discover tab: the most downloaded GGUF
   repositories appear, with their author, downloads and licence. Search
   `qwen2.5-0.5b-instruct`; the results change once you stop typing.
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
   and "The model is ready".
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
    In My models, "Import a file…" a file that is not a model (any text
    file): "This file is not a GGUF model." Import `copy.gguf`: it is
    listed as imported from its folder. Remove it: the confirmation says
    the file stays where it is, and it does. The model in use says "In
    use" and cannot be removed.
16. **Window.** Switch EN/FR: every text changes, on the models screen
    too. Switch the system between light and dark: the theme follows.
    Narrow the window below 760 px: the sidebar opens over the
    conversation and closes with Escape. The window cannot be narrower
    than 400 px.
17. **Restart.** Close the window and start the app again (same
    `XDG_DATA_HOME`): the conversations are listed and the one open last
    is shown; the model must be chosen again with Use in My models.
18. **Close during a reply.** Ask for a long story and close the window
    while it is written. The app exits within about 2 seconds. Start it
    again: the story so far is there, marked "Stopped before the end".
    In the data folder, `libria.db` is alone: no `libria.db-wal`, no
    `libria.db-shm`.
19. **Kill during a reply.** Ask for a long story, then from another
    terminal run `pkill -9 -f target/release/libria`. Start the app
    again: every conversation is there, the last message has no reply,
    and a new message gets one.
20. **No token of yours.** Close the app and start it with a token in
    its environment:
    `HF_TOKEN=hf_not_yours RUST_LOG=warn,hf_hub=debug ./target/release/libria`.
    The terminal says `implicit token disabled via
    HF_HUB_DISABLE_IMPLICIT_TOKEN`. (Hugging Face accepts an invalid
    token on public models, so a working Discover would prove nothing;
    `crates/libria-hub/tests/privacy.rs` checks that no token is sent.)
21. **Damaged database.** Close the app, then replace the database:
    `printf 'not a database' > "$XDG_DATA_HOME/org.libria.desktop/libria.db"`.
    Start the app: the window says "LibrIA cannot open its
    conversations", with the file's path and what to do, in the system's
    language; the terminal says why. The file is left as it was.
22. **Clean up.** `rm -rf "$XDG_DATA_HOME"`.

Development builds (`just dev`) keep their conversations in
`libria-dev.db`, so trying them never touches the built app's
`libria.db`.
