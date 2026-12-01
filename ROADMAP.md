# Roadmap

Follow-ups agreed with the maintainer and not scheduled yet. Each one
says why it matters and, when it was discussed, the approach in mind.
The limitations of the current release are listed in the README's
[known limitations](README.md#known-limitations).

## Model support

- **Run the model's Jinja chat template when llama.cpp does not
  recognise it.** llama.cpp's built-in template engine only knows 54
  formats, found by their markers, so newer families are refused with
  `UnsupportedChatTemplate` (Gemma 4, whose turns are marked `<|turn>`
  and `<turn|>`, is the first one met). Approach: in `libria-llama`,
  render `tokenizer.chat_template` with the pure-Rust `minijinja` crate
  when the built-in engine refuses it, as `llama-cpp-2`'s documentation
  suggests. To check: Python-style methods used by real templates
  (`.get()`, `tojson`, `dictsort`), the variables they expect
  (`messages`, `add_generation_prompt`, `bos_token`…), and tests on
  several real templates. A new dependency, so its licence and
  `cargo deny` come first.
- **Support newer architectures by updating `llama-cpp-2`.** The
  llama.cpp bundled by `llama-cpp-2` 0.1.161 does not know `lfm3`
  (LFM3 models fail with `unknown model architecture`). llama.cpp knows
  it since v0.9.0, and the main branch of `llama-cpp-rs` bundles that
  version since 2026-11-11 (commit d94c594), but no release includes it
  yet. Update once a release does, and re-run `just test-model`.
  Depending on a git revision instead was set aside: it needs a git
  source allowed in `deny.toml` and ships unreleased code.
- **Say why a model was refused.** An unknown architecture reaches the
  user as a generic `engine_failure`; the reason is only in the log.
  Give it a code of its own (for example `unsupported_architecture`)
  that names the architecture, read from `general.architecture` in the
  GGUF header (`model_file.rs` already reads the header's first bytes).
  Decide how to tell an unknown architecture from a damaged file or a
  lack of memory, since llama.cpp only reports that loading failed.
- **GPU in the desktop app.** `libria-llama` has `cuda` and `vulkan`
  features, but `libria-desktop` does not forward them, so the app runs
  on the CPU. Forward them as features of the desktop crate (Vulkan is
  the path for the maintainer's AMD integrated GPU).

## Conversations

- **A "new conversation" action.** Once a conversation fills the
  context window, every message is refused as `context_too_long` and
  only a restart helps. The `create_conversation` use case exists; a
  command and a button remain.
- **Tell a reply cut by a limit from a finished one.** When generation
  stops at `max_tokens` or because the context window is full, the port
  returns `Ok` and the reply is recorded as complete. Have
  `InferenceEngine::generate` return why it stopped, and record such a
  reply as interrupted.
- **Keep conversations and hold several.** The domain and the use cases
  handle several conversations through the `ConversationRepository`
  port, but the desktop app keeps them in memory (`MemoryRepository`)
  and shows one. The project plan has SQLite storage (`libria-store`)
  and a list of conversations on screen.
- **Editable generation settings.** Temperature, top_p and `max_tokens`
  always use their defaults.

## Desktop app

- **A failed load can hide a model that is still loaded.** When the
  engine's pre-check refuses a file (`ModelNotFound`,
  `UnsupportedFormat`), the previous model stays loaded, yet the screen
  shows "no model loaded" (`ChatSession`'s load failure path). The
  screen could keep showing the previous model in that case.
- **An installer.** `bundle.active` is `false` in `tauri.conf.json`, so
  the app is built from source and run from `target/release`.
- **Move to Tauri 2.13** once `tauri-plugin-dialog` uses version 0.19 of
  the GTK bindings, as Tauri 2.13 does (see the desktop README).

## Code health

- **Decide a model's format and name outside the shell.**
  `model_at` in `src-tauri/src/worker.rs` assumes every file is GGUF and
  names the model after its file, and `fileName` in
  `src/lib/chat/session.svelte.ts` derives the name again from the
  path. Move both into the application layer when Safetensors arrives,
  and send the name to the screen.
- **Log a panicked command.** `in_blocking_pool` in
  `src-tauri/src/commands.rs` turns a panic into `internal` without
  logging it; the default panic hook prints it, but not through the log.
- **Small clean-ups.** The field's 220 px limit is written twice in
  `Composer.svelte` (script and CSS); `?? path` in `fileName` can never
  apply, since `split` always returns at least one piece; the comment
  above the field's auto-grow effect only restates the code.
- **Duplicate crates.** `cargo deny` warns about some twenty crates
  present in two versions, all in Tauri's dependency tree; revisit after
  the Tauri update.

## Release process

- **Write down the release checklist.** Keep the ten-step manual test
  script of 0.1.0 in `docs/RELEASING.md`, so every release runs it on
  the built app (where the Content Security Policy applies).
