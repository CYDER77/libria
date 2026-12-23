# libria-llama-server

The LibrIA inference adapter that runs GGUF models with `llama-server`,
llama.cpp's own HTTP server, in a process of its own
([ADR 0002](../../docs/adr/0002-gguf-engine-llama-server.md)). It implements
the `InferenceEngine` port with `LlamaServerEngine`, and the
`EngineDescription` port with `LlamaServerDescription`. No process or HTTP
type appears in its public API.

The desktop app runs every GGUF model with it.

## The engine it runs

The app gives a `ServerProgram`: the path of the executable and a checksum.
`just fetch-engine` installs the pinned one in `engines/installed`
([tools/engine](../../tools/engine/README.md)), where
`ServerProgram::installed` finds it for the developers' builds and tools:
its checksum is then the one written beside it, not a pinned one.

Before each start, every file of the engine's folder is checked: the
checksum given is that of the folder's `SHA256SUMS`, which holds the
checksum of each file. The executable alone would prove little: it is a
launcher of 18 KB, and the engine is in the libraries beside it. A file the
list does not name is refused too, since the server loads the plugins it
finds there. This guards against a damaged, mixed or replaced engine, not
against someone who can change both the folder and the app.

## Starting and stopping

- **This machine only:** `--host 127.0.0.1`, on a port the system picks at
  random. The port is free for a moment before the server opens it; if
  another program took it, the server ends and the load fails.
- **A key per start:** 32 random bytes in `LLAMA_API_KEY`, in the server's
  environment, since any user of the machine can read a command line. Every
  request but `/health` must carry it, so neither another program nor a web
  page open in a browser can use the server.
- **No web page, no network:** `--no-ui`, `--offline`. LibrIA's own requests
  ignore the proxy the environment may name.
- **A clean environment:** the variables that configure llama.cpp
  (`LLAMA_…`, `AIP_…`, `GGML_BACKEND_PATH`) are not passed on, and the
  engine's libraries come before those of `LD_LIBRARY_PATH`.
- **The memory is LibrIA's choice** (`LlamaServerSettings`): the context
  window, one reply at a time, at most 2 GiB of conversations set aside.
- **Ready** when `/health` answers 200. A server that ends before, or takes
  longer than `ready_timeout`, makes the load fail.
- **Stopping:** SIGTERM, then SIGKILL after `stop_timeout`.
- **No orphan:** the server ends with the app, however the app ends.

  | System | How | State |
  |---|---|---|
  | Linux | `PR_SET_PDEATHSIG`: the kernel kills the server when the *thread* that started it ends, so a model must be loaded on a thread that lasts | tested |
  | Windows | a Job Object that ends its processes when the app's handle closes | **compiled, never run** |
  | macOS, others | none found yet: the server is not started, and loading fails | compiled |

## Replies

- `/v1/chat/completions`, streamed. A temperature, a top-p and a seed are
  sent only if the user chose them, so that what the model's file
  recommends (`general.sampling.*`) applies otherwise.
- **Cancelling** closes the connection, on which the server stops writing
  after a token or two. It is possible between two pieces of text, not yet
  while the model reads a long conversation.
- **Reasoning**, which the server gives apart whatever marks the model
  uses, is put in the text between `<think>` and `</think>`, and taken out
  again when the conversation is sent back. A workaround: the port has one
  stream of text until task 4b.7.
- The server sends a sign of life every 10 seconds while it reads a long
  conversation, so `silence_timeout` (60 seconds) without a byte means that
  it hangs.

## Errors

| What happens | `InferenceError` | Model still loaded |
|---|---|---|
| The file is missing, not GGUF, a companion of a model (a vision projector), incomplete (a later part of a split model included), of an architecture that does not chat or that llama.cpp does not know, or without a chat template (checked before the server starts) | `ModelNotFound`, `UnsupportedFormat`, `CompanionFile`, `IncompleteModel`, `NotChatModel`, `UnsupportedArchitecture`, `MissingChatTemplate` | the one before |
| The engine's files are not the expected ones | `EngineFailure` | the one before |
| The server refuses the model (exit status 1) | `EngineFailure` with its last log lines, or `UnsupportedChatTemplate` | none |
| The server is not ready in time, or stops answering | `EngineTimedOut` | none, the server is stopped |
| The server ends by a signal, or during or between replies | `EngineCrashed` with its last log lines | none |
| The conversation does not fit | `ContextTooLong` | yes |
| Any other failure of one reply | `EngineFailure` | yes |

The checks made before the server starts read the file's header with
[libria-gguf](../libria-gguf/README.md) and apply the domain's rule
(`HeaderFacts::refusal`), the one the library applies to a file to import. A
damaged header is left to the server, whose log says what is wrong with it.

The server's output goes to the app's log under the name `llama_server`,
with its own levels (`RUST_LOG=llama_server=info`). It holds neither the
conversations nor the key.

One reason is recognised by the words of the log, `chat template parsing
error`, which a new build may change: `just test-model` checks it.

## What the engine can run

`engines/llama-server-capabilities.toml`, read in llama.cpp's sources by
`just engine-capabilities` and built into the crate, holds the architectures
and the tensor types. A chat template is judged by the server itself
(`--chat-template-file <file> --help`, about 10 ms, without a model).

## Speed

The server counts the physical cores itself and runs one thread on each. It
keeps what it has read of a conversation, so the next reply reads only the
new messages, and sets the conversations before aside, in at most
`prompt_cache_mib`. On the GPU (the Vulkan and CUDA engines) it decides how
much of the model fits there. The measures are in
[ADR 0002](../../docs/adr/0002-gguf-engine-llama-server.md).

## Tests

- `just test`: the pure parts, then everything else against a fake server
  (`tests/fake_server/llama_server.rs`), a small program that answers
  `/health` and streams a reply, and that a script tells how to misbehave.
  Both contract suites run against it.
- `just test-model`: the same contract with the real server, installed if
  it is not, and the model `LIBRIA_TEST_MODEL` names. `LIBRIA_ENGINE=cpu`
  picks another variant than the usual one.
- The Windows code: `cargo check --target x86_64-pc-windows-gnu -p
  libria-llama-server --tests`, after `rustup target add
  x86_64-pc-windows-gnu`.

A small model is enough for `just test-model`; this one is suggested:
[Qwen2.5-0.5B-Instruct](https://huggingface.co/Qwen/Qwen2.5-0.5B-Instruct-GGUF),
file `qwen2.5-0.5b-instruct-q4_k_m.gguf` (491 MB, Apache-2.0 licence). It
replies well in French, so the tests also check a real stream with accents.

```sh
mkdir -p ~/models
curl -L -o ~/models/qwen2.5-0.5b-instruct-q4_k_m.gguf \
  https://huggingface.co/Qwen/Qwen2.5-0.5B-Instruct-GGUF/resolve/main/qwen2.5-0.5b-instruct-q4_k_m.gguf
# expected SHA-256: 74a4da8c9fdbcd15bd1f6d01d621410d31c6fc00986f5eb687824e7b93d7a9db
sha256sum ~/models/qwen2.5-0.5b-instruct-q4_k_m.gguf

LIBRIA_TEST_MODEL=~/models/qwen2.5-0.5b-instruct-q4_k_m.gguf just test-model
```
