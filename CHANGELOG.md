# Changelog

All notable changes to this project are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Added

- Cargo workspace with the `libria-domain` and `libria-application` crates.
- Shared package metadata and lints, pinned stable toolchain.
- `just ci` pipeline: rustfmt, clippy, tests and cargo-deny.
- Dual MIT / Apache-2.0 licence.
- Domain model in `libria-domain`, validated at construction:
  `Conversation` (turn-taking: no user message while a reply is in
  progress; replies end complete or interrupted), `Message` and `Role`,
  `GenerationParams` (temperature, top_p, max_tokens, seed with documented
  ranges and defaults), `ModelDescriptor` and `ModelFormat` (GGUF), and
  the `DomainError` enum.
- Dependencies `thiserror` and `uuid`; `Unicode-3.0` added to the allowed
  licences for `unicode-ident`.
- `InferenceEngine` port in `libria-application`: synchronous model
  loading and streamed generation, cancelled between chunks by the
  caller's sink, with the `InferenceError` enum.
- Use cases `load_model` and `send_message`: the reply is streamed to the
  caller, kept as interrupted when cancelled or when the engine fails,
  and the conversation always ends ready for the next message.
- `ApplicationError` enum, including `EmptyReply` for a reply with no text.
- `FakeEngine` (scripted chunks, optional failure, recorded calls) behind
  the new `test-support` feature.
- `InferenceError::MissingChatTemplate` and
  `InferenceError::UnsupportedChatTemplate`, for models whose chat
  template is absent or cannot be applied.
- `libria-llama` crate: `LlamaEngine`, the llama.cpp implementation of
  `InferenceEngine` (through `llama-cpp-2`), and `LlamaSettings` (GPU
  layers, context window). It starts the backend once per process, builds
  the prompt from the GGUF chat template, streams valid UTF-8 even when a
  character spans two tokens, stops on end of generation, `max_tokens`,
  full context or cancellation, refuses a conversation longer than the
  context window, and checks the model file before loading it.
- Cargo features `cuda` and `vulkan` on `libria-llama`; CPU by default.
- `just test-model` recipe for the tests that need a real model
  (`LIBRIA_TEST_MODEL`); Qwen2.5-0.5B-Instruct suggested.
- `BSD-3-Clause` (bindgen) and `ISC` (libloading) added to the allowed
  licences; both are build-time dependencies of llama-cpp-2.
- `FakeEngine::requiring_a_loaded_model`, so a fake refuses to reply with
  `NoModelLoaded` until a model has loaded, as a real engine does.
- Desktop app in `apps/desktop` (Tauri 2.12, Svelte 5, TypeScript, Vite):
  - `ChatWorker`: one thread owns the engine and the conversation; it
    runs one long job (load or reply) at a time and refuses a second one
    as busy; a stop flag interrupts a reply between two chunks.
  - Commands `load_model`, `send_message` (streams the reply through a
    Tauri channel), `stop_generation` and `get_conversation`; none blocks
    the UI thread.
  - `ErrorCode`: failures cross to the frontend as stable snake_case
    codes, translated by the UI.
  - A bare test page, with a typed English/French i18n layer.
  - Minimal capabilities: only `dialog:allow-open`, for the file picker.
  - Ignored tests running the worker with a real model, in
    `just test-model`.
- `just dev` starts the app; `just web` type-checks the frontend and
  builds it, and runs in `just ci`.
- Licences for Tauri's dependencies: `Zlib` and
  `Apache-2.0 WITH LLVM-exception` allowed, `MPL-2.0` allowed for five
  named crates only (Servo's CSS crates and option-ext).
- Chat screen in the desktop app (Svelte 5), replacing the test page:
  - an empty state inviting to choose a `.gguf` file (native dialog,
    filtered), a loading indicator, then the model's file name in the
    top bar with a button to change it;
  - the conversation with names in the left margin and streamed replies;
    it follows new text unless the user has scrolled up, and comes back
    down when the user sends a message;
  - a field where Enter sends and Shift+Enter starts a new line (not
    while an input method composes); Stop (or Escape) replaces Send
    while a reply is written;
  - replies rendered as Markdown (markdown-it, raw HTML off, images off)
    and sanitized with DOMPurify; code blocks with their language and a
    copy button; web links open in the default browser;
  - English and French texts switchable at run time, the system
    language by default, the choice remembered; error codes translated;
  - light and dark themes following the system, visible keyboard focus
    everywhere, reduced motion respected.
- `ChatSession` (the screen's state and actions) and the `Backend`
  interface it talks through: `tauriBackend` in the app, `FakeBackend`
  in tests.
- Frontend tests with Vitest, Testing Library and jsdom, run by
  `just web` and therefore `just ci`.
- `tauri-plugin-opener` 2.7, allowed to open `http` and `https` URLs
  only (`opener:allow-open-url` with a scope).

### Changed

- `just lint` and `just test` enable the `test-support` feature instead of
  `--all-features`, so the GPU features are not built by `just ci`.
- `just web` also runs the frontend tests.
- The i18n layer is reactive (`i18n.m`, `i18n.locale`) instead of a
  language fixed at start-up.
