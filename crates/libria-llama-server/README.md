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
- **The context window** suits the model and the machine, unless
  `LlamaServerSettings::context_size` sets one: all the model was trained on
  (`--ctx-size 0`), shortened by the server to what fits (`--fit on`), never
  under the shortest worth having (`--fit-ctx`: 16,384 tokens, or the model's
  own maximum when shorter). `--fit-target` tells it what to leave free, card
  by card (`window.rs`): a tenth of the memory, 1 GiB at least, and what it
  does not count itself, namely what the other programs hold of a memory the
  card shares with the computer, and the conversations set aside.
  When a load with such a window crashes or lacks memory, it is tried once
  more with exactly the shortest one: some graphics drivers fail on a window
  they said would fit. **That second try was only tested with the fake
  server.**
- **What the server chose** is read back from `/props`: the window, and the
  sampling it uses by itself (temperature, top-k, top-p, min-p). The model's
  header tells which of these its file recommends, `/props` does not.
- One reply at a time, at most 2 GiB of conversations set aside.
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
- **Counting:** `count_tokens` sends the same body to
  `/v1/chat/completions/input_tokens`, which lays the conversation out and
  counts it without the model reading it.
- **Cancelling** closes the connection, on which the server stops writing
  after a token or two. It is possible between two pieces of text, not yet
  while the model reads a long conversation.
- **Reasoning** comes apart from the answer (`reasoning_content`) whatever
  marks the model uses, and is handed over apart. Once the server is ready,
  its template is tried on a short conversation (`/apply-template`), which
  tells two things no header says:
  - whether it reads the reasoning of earlier replies again. Only then is it
    sent back, in its own field, and only while `max_tokens` still fit in
    the context window after it; otherwise the answers go alone;
  - whether it obeys `enable_thinking`: only then can the user turn the
    reasoning off.

  `/props` tells a third, the levels of effort the template knows. Of low,
  medium and high (or `xhigh`, for a model without `high`), the nearest to the
  user's choice goes with each request (`reasoning_effort`), as a part of the
  prompt; nothing is asked of a
  template that knows none of them, or of a model told not to think.
- **A budget** (`reasoning_budget_tokens`, in each request: the length the
  user chose, never more than half of its `max_tokens`) ends the
  reasoning, so that the answer keeps room; so does the user, through
  `/v1/chat/completions/control`. The server then adds a sentence that
  tells the model to answer (`END_OF_REASONING`): without it, Qwen3.8-27B in
  1 bit went on thinking in its answer, 2 times out of 12, and none of 8
  with it. **Not for the harmony format** (gpt-oss), told by its
  `<|channel|>` mark: the pinned build then breaks some replies, a
  workaround to try again with each build.
- **Muse Glimmer and Muse Spark** do not mark their reasoning by tags but by
  who each part of the reply is for, and the pinned build does not tell its
  sampler so: it then answers `{"success": true}` when asked to end the
  reasoning, and does nothing. LibrIA gives it the marks with each request
  (`reasoning_budget_start_tag`, `reasoning_budget_end_tags`), another
  workaround to try again with each build. They get an empty sentence (left
  out, the server would not end the reasoning): their marks
  already say that the answer is for the user, and writing one took Muse
  Glimmer 3.5 s more before each answer.
- **Why a reply ended:** the server says `length` for both limits. When it
  wrote fewer tokens than `max_tokens`, the context window was full.
- **Going on with a reply** its length had cut: it is sent as the last
  message, with `continue_final_message`, from its answer or, if it was
  still thinking, from its reasoning.
- The server sends a sign of life every 10 seconds while it reads a long
  conversation, so `silence_timeout` (60 seconds) without a byte means that
  it hangs.

## Errors

| What happens | `InferenceError` | Model still loaded |
|---|---|---|
| The file is missing, or not GGUF | `ModelNotFound`, `UnsupportedFormat` | the one before |
| Our checks refuse the model | `Unusable` with the reason, no details | the one before |
| The engine's files are not the expected ones | `EngineFailure` | the one before |
| The server ends before it is ready, its error lines saying why | `Unusable` with the reason and the details | none |
| The same, its lines not understood | `EngineFailure` with the details, or `EngineCrashed` when it did not end by itself | none |
| The server is not ready in time, or stops answering | `EngineTimedOut` with the details | none, the server is stopped |
| The server ends during or between replies | `EngineCrashed` with the details | none |
| The conversation does not fit | `ContextTooLong` | yes |
| Any other failure of one reply | `EngineFailure` | yes |

**Our checks** run before the server starts and before the model in use is
let go (`check_model`, which `load_model` runs too):

1. The file's header, read with [libria-gguf](../libria-gguf/README.md) and
   judged by the domain's rule (`HeaderFacts::refusal`), the one the library
   applies to a file to import: a companion of a model, an incomplete or a
   damaged one, one that does not chat, an architecture or a tensor type
   llama.cpp does not know, no chat template. A file cut in its last tensor
   passes: only the engine knows how long that one is. A split model is
   loaded from its first part, and llama.cpp finds the others beside it by
   their names (`…-00002-of-00003.gguf`): each is checked too, and a missing
   one is named (`MissingFiles`).
2. The memory: the file, all the parts of a split one, and the shortest window worth having (16,384 tokens,
   or the model's own maximum when shorter), against the memory
   free in the computer and in its graphics cards together (`llama-server
   --list-devices`), counting what the model in use will give back. Only a
   model that clearly fits nowhere is refused; when a size is not known, the
   model is let through. A graphics chip that shares the computer's memory is
   not counted twice when the Vulkan backend's log says so (`uma: 1`); with
   another backend, which says nothing, it is.

**The server's words** only complete them (`refusal.rs`): a few phrases,
looked for in the lines it logs as errors (`E`), the others repeating what the
model's file says. A new build may change them: `just test-model` checks the
main ones, and one that is not understood is only a less precise error.

**The details** are the engine's name and build, how it ended and its last 20
lines, for a bug report: without the folders of the model and of the engine,
nor any control character.

The server's output goes to the app's log under the name `llama_server`,
with its own levels (`RUST_LOG=llama_server=info`). It holds neither the
conversations nor the key.

## What the engine can run

`engines/llama-server-capabilities.toml`, read in llama.cpp's sources by
`just engine-capabilities` and built into the crate, holds the architectures
and the tensor types. A chat template is judged by the server itself
(`--chat-template-file <file> --help`, about 10 ms, without a model), once
for each template: a `LlamaServerDescription` and its clones share what they
learnt. When the server cannot run (it is not installed), the template is
not known, neither accepted nor refused.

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
- `just test-thinking`: the rules of a model that thinks, with the one
  `LIBRIA_TEST_THINKING_MODEL` names. Run with Qwen3.8-27B, gpt-oss-20b,
  Inkling-2-Mini and Muse-Glimmer-1.5-30B.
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
