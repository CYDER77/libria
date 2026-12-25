# ADR 0001: The engine for safetensors models

- **Status:** accepted by the maintainer, 2026-12-03.
- **Evidence:** branch `spike/safetensors`, folder `spikes/` (throwaway
  programs, never merged; their README says how to run them again).

## Context

LibrIA runs GGUF models through llama.cpp (`libria-llama`). Safetensors
models come next, and loading LoRA adapters is needed in milestone 6. A
safetensors model is a folder: `config.json`, `tokenizer.json`,
`tokenizer_config.json` (which holds the chat template),
`generation_config.json` and one or more `*.safetensors` files of
unquantized weights, usually BF16.

The engine must fit what is already decided:

- the `InferenceEngine` port is synchronous: `load_model`, then `generate`,
  which hands each piece of text to a callback and stops when the callback
  returns `ControlFlow::Break`. The desktop app gives the engine a plain
  thread of its own. No async in the application crate;
- an adapter crate hides its library completely and never panics;
- `cargo deny` passes with `deny.toml`: crates.io only (no git source),
  the licence allow-list, no known vulnerability;
- nothing goes online unless the user asks.

Everything below was measured on the maintainer's machine: AMD Ryzen AI 9
HX 370 (12 cores, 24 threads), 62 GB of memory, Radeon 890M integrated
GPU, no usable NVIDIA GPU, Arch Linux, Rust 1.97.1. The model is
`Qwen/Qwen2.5-0.5B-Instruct` in safetensors (BF16, 988 MB), the same model
as LibrIA's GGUF test model (Q4_K_M), so the two formats compare like for
like apart from precision. Only this one architecture (`qwen2`) was run.
The LoRA adapter is `mavrii-dev/qwen2.5-0.5b-instruct-python-lora`
(rank 16, alpha 32, seven projections per layer, Apache-2.0).

## Options

1. **candle** 0.11.1 (Hugging Face): a tensor library with model
   implementations (`candle-transformers`). Spiked.
2. **mistral.rs**: a complete inference engine built on candle. Spiked
   with 0.8.1, the last version on crates.io; 0.9.5, the current one, is
   only on GitHub, and only its dependency graph was checked.
3. Looked at and set aside without a spike:
   - **Crane** (crane-core 26.9.0, MIT): a thin engine over candle 0.11;
     one main author, 325 downloads in 90 days. It adds little to candle
     and nothing to its GPU support.
   - **burn** 0.22: has Vulkan (wgpu) and ROCm backends, but no general
     loader for Hugging Face chat models; its LLMs are examples in another
     repository.
   - **RAI** (CPU only, its own 4-bit format, created in August 2026),
     **Legion** (MoE serving on NVIDIA unified memory), **ONNX Runtime**
     (needs an ONNX export, done in Python), **kalosm** (last release
     February 2025).

## Findings

### Build

|                                        | candle 0.11.1                 | mistral.rs 0.8.1                                    |
|----------------------------------------|-------------------------------|-----------------------------------------------------|
| CPU build on Linux, clean, release     | yes, 44 s                     | yes, about 130 s                                    |
| Spike binary, stripped                 | 9.9 MB                        | 58.7 MB                                             |
| Crates in the lockfile                 | 203, of which 80 new to LibrIA | 675, of which 257 new to LibrIA                    |
| CUDA build (compiled, not run)         | yes with CUDA 13.4: 94 s, 55 MB | refuses CUDA 13.4 (its build script stops at 13.2); yes with CUDA 13.2: about 5 min, 118 MB |

For comparison, LibrIA's release binary weighs 26.5 MB and its lockfile
holds 634 crates. The CUDA toolkits came from NVIDIA's pip wheels in a
scratch folder, since the machine has none. In both cases the CUDA binary
does not start where NVIDIA's libraries are missing (`libcublas`,
`libcurand` and `libcudart` are linked dynamically), and neither falls
back to the CPU by itself: candle's `Device::cuda_if_available` returns
`CUDA_ERROR_NO_DEVICE`, and the mistral.rs CUDA build panics (an
`unwrap` on the output of `nvidia-smi`) unless the data type is given
explicitly.

### Platforms (stated, not tested here)

Both run their CI on Linux, Windows and macOS, and check their Metal
backend on macOS; both offer Accelerate (macOS) and MKL (x86). Neither has
a Vulkan or ROCm backend: only open pull requests (candle #4110 Vulkan,
#3801 ROCm, #3379 wgpu; mistral.rs #2540 Vulkan, on a candle fork). On the
maintainer's AMD machine a safetensors model would run on the CPU, where
GGUF models can use the GPU through llama.cpp's Vulkan backend.

### Fit with the port

- **candle** is plain synchronous Rust: no runtime, no thread of its own
  apart from rayon's global pool for matrix products, sized once per
  process (`RAYON_NUM_THREADS` or `ThreadPoolBuilder::build_global`); 12
  threads gave 21 tokens/s against 12 with the default 24. The generation
  loop is the adapter's own: tokenizer, chat template, sampling, stop
  tokens, decoding the stream. For `qwen2` the spike needed about 150
  lines. The port fits as it is.
- **mistral.rs** is async (tokio). `mistralrs::blocking::BlockingModel`
  owns a multi-threaded tokio runtime and blocks the caller; it panics
  only when called from inside a tokio runtime, which the engine thread
  is not. Behind it the engine runs a scheduler thread of its own that
  batches several requests together; LibrIA's queue sends one at a time.
  The port fits too: `generate` reads the blocking stream and calls the
  callback, the async side stays inside the adapter as in `libria-hub`.
  The cost is a second tokio runtime in the process, and the LoRA builder,
  which has no blocking wrapper, so the adapter drives the runtime itself.
  Loading from a local folder stayed offline (checked in a network
  namespace without network), with `TokenSource::None` so that it never
  reads the user's Hugging Face token.

### Chat template, cancellation, streaming

|                 | candle                                                                 | mistral.rs                                                              |
|-----------------|------------------------------------------------------------------------|-------------------------------------------------------------------------|
| Chat template   | none: the spike renders `tokenizer_config.json`'s template with minijinja, as the GGUF roadmap item plans to | built in (Jinja, from `tokenizer_config.json` or `chat_template.jinja`), also tool calls and reasoning parsers |
| Cancellation    | the adapter's loop stops between two tokens (5 chunks then stop: 0.34 s in all) | drop the stream; the engine notices when it next sends a chunk, so one token later. The next request answered at once (first chunk 0.31 s) |
| Streaming       | one token at a time; the adapter decodes and holds back incomplete UTF-8, as `libria-llama` does | one chunk per token, the token count in the last chunk                  |
| Architectures   | about 25 text families in `candle-transformers` (llama, mistral, qwen2/3, gemma 1–4, phi 3, olmo, granite, glm4, deepseek2, lfm2…), each with its own types: the adapter maps `config.json`'s `model_type` to them | about 20 text families detected from `config.json` by themselves, plus vision models |

### Memory and speed on the CPU

Same prompt, 12 threads, median of three runs; memory is the resident size
after loading and its peak during the run.

| Engine, precision                     | After load | Peak     | Load   | First chunk | Tokens/s |
|---------------------------------------|-----------:|---------:|-------:|------------:|---------:|
| candle F32                            | 1,921 MiB  | 2,862 MiB| 0.47 s | 0.15 s      | 21       |
| candle F16                            |   968 MiB  | 1,909 MiB| 0.86 s | 0.33 s      | 31       |
| candle BF16 (one run)                 |   955 MiB  | 1,896 MiB| 0.52 s | 0.29 s      | 6.5      |
| mistral.rs F16 (its choice on CPU)    | 1,301 MiB  | 2,072 MiB| 2.51 s | 0.31 s      | 30       |
| mistral.rs F32                        | 2,228 MiB  | 2,998 MiB| 1.85 s | 0.16 s      | 22       |
| mistral.rs BF16                       | fails: "unsupported dtype BF16 for op matmul" | | |      |          |
| mistral.rs F16, quantized to Q4K at load | 868 MiB | 1,627 MiB| 2.65 s | 1.25 s      | 23       |
| mistral.rs F16, quantized to Q8_0 at load (one run) | 1,047 MiB | 1,684 MiB | 2.54 s | 1.69 s | 18 |
| **llama.cpp, GGUF Q4_K_M** (LibrIA's engine, 4096-token context) | 546 MiB | 620 MiB | 0.14 s | 0.05 s | 119 |

- The peak is about the weights plus the file itself, read or mapped
  during the load. With a memory map the file's pages can be dropped by
  the kernel; llama.cpp maps GGUF files the same way.
- BF16, the weights' own type, is slow (candle) or refused (mistral.rs) on
  the CPU, so both run F16 there. F16 has a narrower range than BF16: a
  model whose activations overflow it would need F32 and twice the memory.
  Not seen with Qwen2.5; not checked on other families.
- Quantizing at load (mistral.rs's "ISQ") saved a third of the memory but
  made the first chunk four times slower and decoding no faster on this
  CPU. With a 0.5B model the unquantized embedding table (151,936 × 896)
  weighs a lot; larger models should save more. Not measured.
- candle cannot quantize safetensors at load: its quantized models
  (`quantized_qwen2`, `quantized_llama`…) only read GGUF. Doing it would be
  the adapter's own code per family.
- Whatever the engine, an unquantized safetensors model on the CPU is about
  four times slower than the same model as Q4_K_M GGUF, and takes about
  twice its memory in F16.

### LoRA

- **mistral.rs** loads LoRA and X-LoRA adapters (`LoraModelBuilder`) and
  can switch adapters per request. In 0.8.1 an adapter is fetched by its
  hub id only: given a local folder, it asked huggingface.co for it and
  failed offline. Laying the adapter out as a Hugging Face cache
  (`HF_HUB_CACHE`) loaded it offline, a workaround. 0.9.x accepts a local
  folder (its code, read, not run).
- **candle** has no LoRA support in `candle-nn` or `candle-transformers`
  (`candle-lora` is on GitHub only). Merging an adapter at load time
  works for every architecture through a `VarBuilder` backend that adds
  (alpha / r) · B · A to each weight it targets: 168 weights in the spike,
  about 50 lines, and the replies took the adapter's style (code at once,
  no preamble). Changing adapter means loading the model again.
- For fine-tuning itself (milestone 6, not evaluated here): candle has
  automatic differentiation and optimizers (AdamW); mistral.rs only runs
  models.

### cargo deny, with LibrIA's `deny.toml`

- **candle**: advisories, bans, sources pass. Licences pass too: the only
  errors are licences allowed by `deny.toml` that the spike's smaller graph
  does not use. Duplicate-version warnings only (`thiserror`, `syn`,
  `hashbrown`, `getrandom`, `fancy-regex`).
- **mistral.rs 0.8.1** fails:
  - advisories: eight vulnerabilities in `zip` 7.4.0 (RUSTSEC-2026-0367,
    -0368, -0369, -0429, -0545 to -0548), pulled by candle-core 0.10.2,
    which requires `zip` ^7.2 and is the candle that mistral.rs 0.8.1
    requires: no update can fix it;
  - licences: 14 crates outside the allow-list, always compiled even for
    text: the `symphonia` audio decoders (11 crates, MPL-2.0),
    `doctest-file` and `recvmsg` (0BSD), `libfuzzer-sys` (NCSA);
  - 53 duplicate-version warnings.
- **mistral.rs 0.9.5** (graph only) fails the same way, plus sources: 11
  crates come from git (mistral.rs itself and a candle revision). That
  candle revision still holds `zip` 8.6.0 and the same eight
  vulnerabilities; candle 0.11.1 on crates.io moved to `zip` 9.

### Licence and upkeep, on 2026-12-03

|                              | candle                                   | mistral.rs                                         |
|------------------------------|------------------------------------------|----------------------------------------------------|
| Licence                      | MIT OR Apache-2.0                        | MIT                                                |
| Releases on crates.io        | 0.9.2 (January), 0.10.0–0.10.2 (March–April), 0.11.0 (June), 0.11.1 (October) | 0.8.0 and 0.8.1 (2 April); none since |
| Releases on GitHub           | the same                                 | about 25 since April, the last v0.9.5 on 19 October; they depend on candle by git revision, which crates.io refuses |
| Open issues / pull requests  | 550 / 494                                | 261 (112 labelled bug) / 186                       |
| Last 100 commits (since June)| 40 authors, the first one 20 %           | 13 authors, the first one 83 %                     |

## Decision

**Run safetensors models with candle**, in a new adapter crate
(`libria-candle`) behind the existing `InferenceEngine` port:

- a closed list of architectures, read from `config.json`'s `model_type`
  and mapped to `candle-transformers`' implementations: `qwen2` first,
  then families one at a time, each with a real-model test; any other is
  refused with an error of its own;
- F16 weights on the CPU, F32 for a family that needs it, the files
  memory-mapped;
- the chat template rendered with minijinja, the same code as the GGUF
  roadmap item "Run the model's Jinja chat template";
- LoRA adapters merged at load time, in milestone 6.

Do not adopt mistral.rs now. Look at it again once its current version is
back on crates.io with candle from crates.io, and `cargo deny` passes.

This is a decision for now, not a definitive one: candle is the only
option that meets the project's rules today, not a comfortable one.

## Is either option good enough? Plainly

- **mistral.rs** is the better engine: it already does what LibrIA would
  have to write (architectures, templates, quantization at load, LoRA,
  prefix caching). But it cannot be used without breaking the project's
  rules: the version on crates.io carries eight known vulnerabilities
  that no update fixes, the current one exists only on GitHub, both pull
  in licences outside the list, it panics in library code, and one person
  writes most of it.
- **candle** is good enough as a foundation, not as an engine: LibrIA would
  own the generation loop and keep the list of architectures by hand, and
  a new family reaches `candle-transformers` later than llama.cpp.
- **Neither** makes safetensors as good as GGUF on this machine: on the
  CPU any unquantized model is four times slower and twice as heavy, and
  neither uses an AMD GPU.

**The fallback**, if owning an engine is not worth it: do not run
safetensors at all, convert them to GGUF when they enter the library and
quantize them with llama.cpp. One engine, quantized speed and memory, the
Vulkan GPU, the existing adapter. Its costs, not spiked: a converter per
family (tensor names and hyper-parameters, mechanical for the llama-like
families), the tokenizer's conversion (the hard part: llama.cpp tells BPE
pre-tokenizers apart by a list of hashes), `llama_model_quantize` called
through `llama-cpp-sys-2`'s raw bindings (`llama-cpp-2` does not wrap it,
so one more `unsafe` block), minutes of CPU and twice the disk while
converting, and PEFT adapters converted to GGUF LoRA, which llama.cpp
loads (`LlamaModel::lora_adapter_init`). It gives no way to fine-tune.

## Consequences

- `ModelFormat` gains a safetensors variant, and a safetensors model is a
  folder, sometimes with its weights split over several files
  (`model.safetensors.index.json`): the library, the catalogue's file
  list and the downloads, built around one file per model, must handle
  folders.
- About 80 new crates, about 10 MB of binary, at most 45 s of clean build
  (the whole spike took 44 s).
  `tokenizers` builds the Oniguruma C library by default (a pure-Rust
  regex feature exists).
- The adapter maps the weights into memory: one `unsafe` block, the risk
  llama.cpp already takes with GGUF files (a file changed while mapped).
- rayon's thread pool is global: the desktop app sizes it once, one thread
  per physical core, as it does for llama.cpp.
- The memory-fit estimate must count safetensors weights as F16 (or F32),
  plus the file during the load.
- GPU later, as features like `libria-llama`'s: CUDA and Metal only. A CUDA
  build ships or requires NVIDIA's libraries, and the adapter must fall
  back to the CPU itself.
- The user should be told that a safetensors model runs slower than its
  GGUF version on the CPU.

## F16 is a matter of model, not of family (2026-12-23)

The decision above takes F32 "for a family that needs it". Within `qwen2`
itself, Qwen2.5-0.5B runs in F16 and DeepSeek-R1-Distill-Qwen-1.5B does not:
every score is NaN from the first token, on every step. In F32 it answers at
about the same speed (24 tokens in 4.3 s, against 3.4 s in F16; 13.8 s in
BF16). No file of the model says it, so each model is tried on a short
prompt once loaded in F16, and loaded again in F32 if its scores are not
numbers, rather than running every model in F32 for twice the memory.
The price: the load reads the weights twice for those models, and every
estimate made before it (the catalogue's, the first check of a load) is
F16's, too low for them.

## A Qwen2 network of our own, for long windows (2026-12-24, task 4b.8)

The decision above runs `candle-transformers`' implementations. For `qwen2`,
the adapter now has its own (`qwen2.rs`), after candle's, because
candle-transformers 0.11.1 is wrong or unusable past a few thousand tokens in
F16:

- **It cannot read a conversation in blocks**: its mask is F32 on the second
  block, and joining it to the F16 one fails. Reading everything at once
  takes memory that grows with the square of the length: 15 GiB for 16,384
  tokens of Qwen2.5-0.5B.
- **It places the tokens in F16**, which holds whole numbers up to 2,048
  only: further on, neighbours get the same place. At 2,048 tokens the best
  score is 11.664 with candle and 11.500 with ours, against 11.510 in F32.

Reading by blocks of 256 tokens costs no speed (170 tokens/s, against 141 at
once). **A workaround**, to drop once candle does both; a test compares the
two networks in F32, where candle's is right. Each family added will need the
same check past 2,048 tokens.

## One network of our own for every family (2026-12-25, task 4b.11)

The section above kept candle's networks for the families to come, each to be
checked past 2,048 tokens. Reading those of candle-transformers 0.11.1 first
showed that most would fail the check:

| Network | What is wrong for LibrIA |
|---|---|
| `qwen2` | a mask of another type on the second block; places in F16 (above) |
| `phi3`, `gemma2`, `gemma3` | places in the type of the weights: F16 confuses neighbours past 2,048 |
| `gemma3` | leaves out `rope_scaling` and `query_pre_attn_scalar`; its mask and its sliding cache disagree past the window |
| `llama` | keeps one mask per length of block, never freed |
| `mistral` | no output layer shared with the embeddings; its sliding mask forgets the earlier blocks |
| `qwen3`, `qwen3_moe`, `smollm3` | nothing found |
| `qwen3_5`, Ministral 3's places, Muse, Qwen4 | not there, nor on candle's main branch |

These families differ from Llama by a few choices each. So **`libria-candle`
now runs them all with one network of its own** (`decoder/`), built from a
plan that says these choices, instead of a corrected copy per family. candle
still gives the tensors, the layers, the CPU and GPU code and the sampler.

What makes this safe to own is what it is checked against: transformers
itself, not candle. For each family a tiny network is written from a formula,
transformers 5.27.1 scores a text with it, and a test compares ours: read at
once, in blocks, and in the type it loads in. 20 of the 21 architectures have
their own (`qwen3_5_text` and its like share the plan of their neighbours).

**The price**: a new family that is no variation of these needs code of ours,
where llama.cpp gets it for free; and transformers' choices must be followed
by hand. This replaces the workaround of the section above rather than adding
to it: there is no longer a plan to go back to candle's networks.

What was not verified: no real model of Gemma, Granite, OLMo, Mixtral, Muse
Glimmer, nor of Qwen's experts has chatted yet. Their networks give
transformers' scores, and their published files hold the weights asked for.

**Left out: Qwen4** (`qwen4_moe`). Its network shares little with these (a
table of word groups, several streams between layers, an indexed attention),
and its smallest model takes 112 GB in F16. GGUF runs it.
