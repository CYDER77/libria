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
conversations are not touched, and the small model of the README
(Qwen2.5-0.5B-Instruct, `Q4_K_M`):

```sh
export XDG_DATA_HOME=$(mktemp -d)
./target/release/libria
```

The app's files are then in `$XDG_DATA_HOME/org.libria.desktop`. Each
step says what to do, then what to see.

1. **First start.** The window opens on "Choose a model to begin"; the
   sidebar says "No conversations yet". The terminal shows no error.
2. **Model.** Click "Choose a .gguf file…": the dialog lists GGUF files
   only. Pick the model: a loading line, then its file name in the top
   bar and "The model is ready".
3. **Reply.** Send "Give me a Markdown list of three fruits, then a
   Python hello world." The reply streams in; the list and the code
   block are rendered, the block names its language, and its Copy
   button puts the code on the clipboard. Enter sends, Shift+Enter
   starts a new line.
4. **Stop.** Ask for a long story; press Stop (or Escape) while it is
   written. The text so far stays, marked "Stopped before the end".
5. **Untrusted text.** Ask for "a Markdown link to https://example.org"
   and click it: it opens in the default browser, not in the window.
   Ask the model to repeat `<img src=x onerror=alert(1)>` exactly: it
   shows as text, and nothing pops up.
6. **Conversations.** Ctrl+N starts a new conversation; send a message.
   Both are listed under "Today", the latest first, each titled after
   its first message.
7. **Queue.** In one conversation ask for a long story; while it is
   written, open the other and send a message. Its row says "Waiting",
   then "Writing…" once the story ends. Back in the first conversation,
   the story kept streaming meanwhile. "Change model" is disabled while
   a reply waits or is written.
8. **Rename and delete.** F2 (or a double click) turns a title into a
   field: Enter saves, Escape keeps the old title, a blank one is
   ignored. Delete asks first, with the focus on Cancel; deleting the
   conversation being answered says its reply will be stopped.
9. **Window.** Switch EN/FR: every text changes. Switch the system
   between light and dark: the theme follows. Narrow the window below
   760 px: the sidebar opens over the conversation and closes with
   Escape. The window cannot be narrower than 400 px.
10. **Restart.** Close the window and start the app again (same
    `XDG_DATA_HOME`): the conversations are listed and the one open last
    is shown; a model must be chosen again.
11. **Close during a reply.** Ask for a long story and close the window
    while it is written. The app exits within about 2 seconds. Start it
    again: the story so far is there, marked "Stopped before the end".
    In the data folder, `libria.db` is alone: no `libria.db-wal`, no
    `libria.db-shm`.
12. **Kill during a reply.** Ask for a long story, then from another
    terminal run `pkill -9 -f target/release/libria`. Start the app
    again: every conversation is there, the last message has no reply,
    and a new message gets one.
13. **Damaged database.** Close the app, then replace the database:
    `printf 'not a database' > "$XDG_DATA_HOME/org.libria.desktop/libria.db"`.
    Start the app: the window says "LibrIA cannot open its
    conversations", with the file's path and what to do, in the system's
    language; the terminal says why. The file is left as it was.
14. **Clean up.** `rm -rf "$XDG_DATA_HOME"`.

Development builds (`just dev`) keep their conversations in
`libria-dev.db`, so trying them never touches the built app's
`libria.db`.
