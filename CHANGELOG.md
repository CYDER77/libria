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

### Changed

- `just lint` and `just test` enable the `test-support` feature instead of
  `--all-features`, so the GPU features are not built by `just ci`.
