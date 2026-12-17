# libria-llama

The LibrIA inference adapter for GGUF models. It implements the
`InferenceEngine` port of `libria-application` with
[llama.cpp](https://github.com/ggml-org/llama.cpp), through the
[`llama-cpp-2`](https://crates.io/crates/llama-cpp-2) crate. It also implements
the `EngineDescription` port with `LlamaDescription`: what this build of
llama.cpp can run, for the compatibility verdict. No llama type
appears in its public API: callers only see `LlamaEngine`, `LlamaSettings`,
`LlamaDescription` and the ports' own types.

## What it does

- Starts the llama.cpp backend once per process, on first use.
- Reads the file's header before llama.cpp loads it, and refuses a file
  that lacks some of its model's layers with
  `InferenceError::IncompleteModel`: a multi-token prediction head
  published alone, for example (Unsloth's `MTP/mtp-….gguf`). The bundled
  llama.cpp loads such a file of the `qwen4exp` architecture without a
  word, then crashes the whole process when the first reply starts. The
  check needs each layer's tensors named `blk.<n>.…`; a split model, or
  one whose layers are named otherwise, is left to llama.cpp.
- Lays out the conversation with the chat template embedded in the GGUF
  file. A file without a template is refused with
  `InferenceError::MissingChatTemplate`, and a template that llama.cpp's
  built-in template engine does not recognise is refused with
  `InferenceError::UnsupportedChatTemplate`, both when the model loads.
- Streams the reply as valid UTF-8 text: a character split between two
  tokens (accents, emoji) is held back until it is complete.
- Stops on the model's end-of-generation token, at `max_tokens`, when the
  context window is full, or when the caller cancels. A conversation that
  does not fit in the context window is refused with
  `InferenceError::ContextTooLong`.
- Translates every llama-cpp-2 error into an `InferenceError`.

Each reply re-reads the whole conversation in a fresh context. This is
simple and always correct, but slower on long conversations than reusing
the previous reply's work, which is a later optimisation.

## Which models load

Two things decide whether a GGUF chat model works, and both depend on the
llama.cpp that `llama-cpp-2` bundles (0.1.161 today):

- **Its architecture** (`general.architecture` in the file) must be one
  llama.cpp knows. If not, loading fails as an `EngineFailure` and
  llama.cpp's log says `unknown model architecture: '<name>'`. Example:
  `lfm3`, known to llama.cpp since its v0.9.0, which no published
  `llama-cpp-2` bundles yet. And it must be a chat model's: llama.cpp
  also knows embedding models, voices, image projectors, OCR models,
  drafts for another model and text diffusion models, which LibrIA
  cannot chat with.
- **Its chat template** must be one that llama.cpp's built-in template
  engine (`llama_chat_apply_template`) recognises. That engine does not
  run the template's Jinja code: it looks for the markers of 54 known
  formats (`<|im_start|>` for ChatML, `<start_of_turn>` for Gemma 1 to
  3…) and writes the matching layout itself. An unrecognised template is
  refused with `UnsupportedChatTemplate` when the model loads. Example:
  Gemma 4, whose turns are marked `<|turn>` and `<turn|>`.

The crate lists the architectures of the bundled llama.cpp in two
constants, which the desktop app gives its catalogue so that Discover
marks a repository before it is downloaded:
`SUPPORTED_ARCHITECTURES`, the chat models (128 today), and
`NOT_CHAT_ARCHITECTURES`, those llama.cpp knows that are no chat models
(26). llama.cpp has no function that lists its architectures, so a test
(`architecture.rs`) reads its table, `LLM_ARCH_NAMES` in
`llama.cpp/src/llama-arch.cpp`, in the sources of the `llama-cpp-sys-2`
crate it is built with (found through `cargo metadata`), and fails while
an architecture is in neither list or in a list but no longer in
llama.cpp. **After updating `llama-cpp-2`**, sort the new ones into a
list: a chat model's unless it is one of the kinds above.

`LlamaDescription` gives the compatibility verdict the same facts, before
anything is downloaded: the two lists of architectures, the 35 tensor
types of the bundled `ggml.h` (a test reads its `ggml_type` enum in the
same sources), and the engine's name with the crate's version (a test
compares it with `cargo metadata`). It judges a chat template with
llama.cpp's built-in engine itself, which needs no model: that function
is not in `llama-cpp-2`'s safe API, so the crate depends on
`llama-cpp-sys-2`, the same version `llama-cpp-2` builds, and calls it in
its one `unsafe` block outside `llama-cpp-2` (`description.rs`).

llama.cpp's own Jinja engine lives in its `common` helper library, which
this crate leaves out to keep the build short, and `llama-cpp-2` does not
expose it to Rust anyway. [ROADMAP.md](../../ROADMAP.md) has the plan for
both cases.

## Settings

`LlamaSettings` is given to `LlamaEngine::new` and applies to every model the
engine loads:

| Setting        | Default                    | Meaning                                                                                       |
|----------------|----------------------------|-----------------------------------------------------------------------------------------------|
| `gpu_layers`   | all (`ALL_GPU_LAYERS`)     | Layers that run on the GPU; 0 keeps the model on the CPU. Ignored by a CPU-only build.        |
| `context_size` | 4096                       | Most tokens for one reply, conversation included; capped at the model's training length.     |
| `threads`      | 4 (`DEFAULT_THREADS`)      | CPU threads that read the conversation and write the reply; one per physical core is fastest. |

llama.cpp does not count the machine's cores: left to itself it uses 4
threads, whatever the processor. The desktop app gives it one per
physical core. Measured on 2026-12-03 with Qwen3.8-27B `UD-Q2_K_XL`
(9.9 GB), release build, CPU only, on an AMD Ryzen AI 9 HX 370 (12
cores, 24 logical), median of two runs:

| Threads | Reading the prompt | Writing the reply |
|---------|--------------------|-------------------|
| 4       | 12.1 tokens/s      | 2.6 tokens/s      |
| 8       | 19.3 tokens/s      | 4.0 tokens/s      |
| 12      | 24.2 tokens/s      | 4.9 tokens/s      |
| 16      | 24.3 tokens/s      | 4.7 tokens/s      |
| 24      | 24.1 tokens/s      | 4.5 tokens/s      |

Threads on the logical cores share the physical ones: they add nothing
to the reading and slow the writing down.

## Cargo features

The crate builds for the CPU by default. Each GPU feature compiles
llama.cpp with that GPU backend:

| Feature  | GPUs                                 |
|----------|--------------------------------------|
| `cuda`   | NVIDIA                               |
| `vulkan` | AMD, Intel and NVIDIA, through Vulkan |

```sh
cargo build -p libria-llama --features vulkan
```

`just ci` builds the CPU version only, so it runs on any machine.

## Build prerequisites on Arch Linux

llama.cpp is compiled from source on the first build (about a minute on a
recent CPU), and its Rust bindings are generated with bindgen, which needs
libclang.

CPU build (the default):

```sh
sudo pacman -S --needed base-devel cmake clang
```

`base-devel` brings the C/C++ compiler, `cmake` drives the llama.cpp build
and `clang` provides libclang. OpenMP, which spreads the work over all CPU
cores, comes with GCC.

Vulkan build (`--features vulkan`), in addition:

```sh
sudo pacman -S --needed vulkan-headers spirv-headers shaderc vulkan-icd-loader
# plus the Vulkan driver of your GPU, one of:
sudo pacman -S --needed vulkan-radeon   # AMD
sudo pacman -S --needed vulkan-intel    # Intel
# NVIDIA: the driver's nvidia-utils package provides Vulkan
```

`vulkaninfo --summary` (package `vulkan-tools`) should list your GPU.

CUDA build (`--features cuda`), in addition: the NVIDIA driver and

```sh
sudo pacman -S --needed cuda
```

The toolkit installs into `/opt/cuda`. Open a new login shell, or add
`/opt/cuda/bin` to `PATH`, so that CMake finds `nvcc`.

## Tests

`cargo test -p libria-llama` (or `just test`) needs no model: it covers
the UTF-8 buffering, the context limits, the error translation, the file
checks and the backend start.

`tests/contract.rs` runs the `InferenceEngine` contract of
`libria-application`, the rules every engine follows, the fake one
included. The rules that load a model are ignored by default. They need
a small GGUF chat model; this one is suggested:

- [Qwen2.5-0.5B-Instruct](https://huggingface.co/Qwen/Qwen2.5-0.5B-Instruct-GGUF),
  file `qwen2.5-0.5b-instruct-q4_k_m.gguf` (491 MB, Apache-2.0 licence).
  It is small enough for any machine and replies well in French, so the
  tests also check a real stream with accents.

```sh
mkdir -p ~/models
curl -L -o ~/models/qwen2.5-0.5b-instruct-q4_k_m.gguf \
  https://huggingface.co/Qwen/Qwen2.5-0.5B-Instruct-GGUF/resolve/main/qwen2.5-0.5b-instruct-q4_k_m.gguf
# expected SHA-256: 74a4da8c9fdbcd15bd1f6d01d621410d31c6fc00986f5eb687824e7b93d7a9db
sha256sum ~/models/qwen2.5-0.5b-instruct-q4_k_m.gguf

LIBRIA_TEST_MODEL=~/models/qwen2.5-0.5b-instruct-q4_k_m.gguf just test-model
# on the GPU:
LIBRIA_TEST_MODEL=~/models/qwen2.5-0.5b-instruct-q4_k_m.gguf just test-model --features vulkan
```

llama.cpp's logs are sent to the `tracing` crate; they stay silent unless
the app installs a `tracing` subscriber.
