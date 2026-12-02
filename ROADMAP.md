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
  `cargo deny` come first. Also decide what to send when two user
  messages follow each other, which many Jinja templates (Gemma,
  Mistral) refuse with `raise_exception`: a conversation ends with the
  user's message after a crash, an engine error or a stop before the
  first word, so the next message makes two in a row. llama.cpp's
  built-in engine accepts them.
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

## Performance

- **Keep one llama.cpp context per conversation.** Each reply opens a
  fresh context and has the model re-read the whole conversation before
  its first word, so the wait grows with the conversation. Measured on
  2026-12-01: Qwen2.5-0.5B-Instruct Q4_K_M, release build, CPU only (AMD
  Ryzen AI 9 HX 370), time from the request to the first chunk, median
  of three:

  | Conversation | 4 threads (llama.cpp's default, used today) | 12 threads |
  |--------------|---------------------------------------------|------------|
  | 370 tokens   | 0.9 s                                       | 0.4 s      |
  | 530 tokens   | 1.2 s                                       | 0.6 s      |
  | 1,150 tokens | 2.8 s                                       | 1.5 s      |
  | 2,080 tokens | 5.4 s                                       | 2.9 s      |
  | 3,000 tokens | 8.2 s                                       | 4.4 s      |
  | 3,940 tokens | 11.4 s                                      | 6.5 s      |

  That is about 2.9 ms per token for the smallest model LibrIA targets;
  a 7B model (not measured here) reads several times slower. Keeping a
  conversation's context (its key-value cache) would make the next reply
  read only the new message. The cost is memory: about 12 KiB per token
  for this model (48 MiB for a full 4096-token window) and about 128 KiB
  per token for a 7B model with grouped-query attention (512 MiB), for each
  context kept. Since the queue lets conversations take turns, keeping
  only the last conversation's context helps only when the same one
  asks twice in a row; a small cache of contexts, or saving a context
  to disk between turns, are the options to weigh. The 12-thread column
  shows a cheaper first gain, not taken yet: llama.cpp uses 4 threads
  unless told otherwise. Measured with a throwaway test that times
  `generate` with `max_tokens` set to 1; it was not kept.

## Conversations

- **Tell a reply cut by a limit from a finished one.** When generation
  stops at `max_tokens` or because the context window is full, the port
  returns `Ok` and the reply is recorded as complete. Have
  `InferenceEngine::generate` return why it stopped, and record such a
  reply as interrupted.
- **Editable generation settings.** Temperature, top_p and `max_tokens`
  always use their defaults.

## Desktop app

- **Error codes for the model catalogue.** The catalogue's errors
  (`Catalog`, `Download`, `Library`, `NotEnoughDiskSpace`,
  `ChecksumMismatch`, and the domain's `InvalidRepositoryId`,
  `EmptyFileName`, `InvalidChecksum`, `ProgressBeyondTotal`) map to
  `internal` in `error_code.rs`, since no command runs those use cases
  yet. Give them codes of their own, in `api.ts` and translated, along
  with the commands that can meet them. The ports' variants each need
  their own message: `Offline`, `TimedOut`, `RateLimited` (with the wait
  when the hub gives one), `RepositoryNotFound` and `NotFound` ("missing
  or private": without a token the hub does not tell them apart), and
  `AccessDenied` for a gated repository (accept its terms on the hub;
  tokens are not supported yet).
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
  the Tauri update. `hf-hub` (in `libria-hub`) adds seven more, mostly
  for other platforms (`core-foundation`, `jni`, `wasi`).
