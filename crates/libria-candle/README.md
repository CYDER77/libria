# libria-candle

The LibrIA inference adapter for safetensors models. It implements the
`InferenceEngine` port of `libria-application` with
[candle](https://github.com/huggingface/candle) 0.11, as decided in
[ADR 0001](../../docs/adr/0001-safetensors-engine.md). It also
implements the `EngineDescription` port with `CandleDescription`: what the
engine can run, for the compatibility verdict (the architectures of
`SUPPORTED_ARCHITECTURES`, the safetensors data types it converts to F16,
which a test loads one by one, and a chat template judged by compiling it
and laying out a sample conversation, as a load does). No candle,
tokenizers or minijinja type appears in its public API: callers only see
`CandleEngine`, `CandleSettings`, `CandleDescription` and the ports' own
types.

## What it does

A safetensors model is a folder in Hugging Face's layout. Before anything
loads, the engine checks it holds every file it reads, and names the
first one missing (`InferenceError::Unusable`, for `Reason::MissingFiles`):

| File                           | Needed for                                             |
|--------------------------------|--------------------------------------------------------|
| `config.json`                  | the architecture (`model_type`) and its settings       |
| `tokenizer.json`               | turning text into tokens and back                      |
| `tokenizer_config.json`        | the chat template, the start and end tokens            |
| `model.safetensors`, or `model.safetensors.index.json` and every file it lists | the weights |
| `generation_config.json`       | optional: more tokens that end a reply, and the sampling its publisher recommends |
| `chat_template.jinja`          | optional: the chat template, in place of the one above |

Then:

- **Architectures**: a closed list of 21 (`families.rs`), read from
  `model_type`; any other is refused for `Reason::UnknownArchitecture`, which
  names it, and so is a network of a family listed that does not write text
  (`architectures`). Weights compressed by any method are refused for
  `Reason::UnsupportedQuantization`. See [The families](#the-families).
- **Chat template**: the model's own Jinja template, run with
  [minijinja](https://github.com/mitsuhiko/minijinja) set up as Hugging
  Face's transformers runs it (`trim_blocks`, `lstrip_blocks`, Python's
  string and dict methods, `raise_exception`, `tojson`, `strftime_now` with
  the date of the `Clock` port, in Greenwich, and `{% generation %}`, which
  writes nothing). A model without
  a template is refused for `NoChatTemplate`; one that does not
  compile, or fails on a one-message conversation, with
  `UnsupportedChatTemplate`, both when the model loads; the reason goes
  to the log.
- **Memory**: before the weights load, the memory the model needs is
  compared with what the computer has to spare, through the
  `SystemMemory` port given to `CandleEngine::new`. A model that does not
  fit is refused for `Reason::TooLarge`, which holds both
  counts, rather than pushing the system into swap. The estimate, from
  the weights' headers and `config.json`: the weights in F16, the
  largest one once more as stored (it is read, then converted), and for each
  token of the window, its keys and values in every layer, the same shared
  out to every head of one layer, and its scores against the 256 tokens read
  at once. The layers that look only so far back, or keep a table of fixed
  size (Qwen3.5), count for what they keep at most, whatever the window; the
  weights of the part that reads images are neither loaded nor counted.
  Qwen2.5-0.5B: 1.16 GiB, and 29.5 KiB per token. Measured with a
  conversation of some 4,000 tokens: 1.92 GiB at the peak, the mapped weights
  file (0.92 GiB) included. The weights files are mapped, not
  read into memory: the system may drop their pages, so they are not
  counted. When the system does not say what it has to spare, the model
  loads.
- **Context window**: the model's `max_position_embeddings` (its
  `sliding_window` when it uses one), shortened to the memory to spare less a
  margin of a tenth of the total, 1 GiB at least (`memory_margin`, in the
  domain). Below 16,384 tokens, or the model's own maximum when shorter, the
  margin is given up, then the model refused. A conversation takes its memory
  only while a reply is written, so `held_bytes` counts the weights alone.
- **Settings**: `settings` gives the window opened, and the temperature,
  top-k and top-p with where each comes from: what the user chose, else
  `generation_config.json`, else 0.8, none and 0.95. The other values that
  file may hold (`repetition_penalty`, `min_p`) are not applied.
- **Order of a load**: everything that can be checked without the
  weights is checked first (files, architecture, template, tokenizer,
  weights headers, and the memory, counting what the model loaded will
  give back), so such a refusal keeps the model loaded. Then the
  model loaded is freed, the memory measured again, and the weights load
  (twice for a model that needs F32, see Precision): a refusal or a failure
  there leaves no model loaded.
- **Damaged weights**: a weights file with a wrong header or cut short is
  refused for `Reason::DamagedFile`, with the library's words as details,
  which name the file and not its folder.
- **Precision**: weights are converted to F16 as they load (to F32 for Gemma
  2 and 3, known to outgrow it). BF16, their
  usual type, runs about five times slower on the CPU (ADR 0001). But F16
  holds nothing above 65,504, and some models go beyond: with
  [DeepSeek-R1-Distill-Qwen-1.5B](https://huggingface.co/deepseek-ai/DeepSeek-R1-Distill-Qwen-1.5B)
  every score is then NaN, and the model writes only "!". Neither the
  weights' headers nor `config.json` tells. So each model, once loaded,
  reads a short conversation laid out by its template; when its scores are
  not numbers, it is freed, the memory it needs in F32 is compared with what
  the computer has to spare, and it is loaded again in F32. A model that
  passes this try and meets such numbers in a later conversation fails that
  reply with an `EngineFailure`, rather than writing gibberish.

  Measured on 2026-12-23 (release build, the machine below):

  | Model | Runs in | Load, without the try | Load, with it | Memory estimated, with 16,384 tokens |
  |---|---|---|---|---|
  | Qwen2.5-0.5B-Instruct | F16 | 0.7 s | 1.2 s | 1.6 GiB |
  | DeepSeek-R1-Distill-Qwen-1.5B | F32 | 2.5 s (F16, no answer) | 4.2 s | 8.5 GiB (4.5 in F16) |
- **Reasoning**: told from the answer by the marks `<think>` and
  `</think>`, which are left out, even when they come in pieces or when the
  template opens the first one itself, as DeepSeek-R1's does; or by whom Muse
  addresses each part of its reply to (` to=self<|message|>`,
  ` to=user<|message|>`). A template that reads `enable_thinking` lets the
  user turn it off, and the levels of `reasoning_effort` it tells apart are
  found by trying them. It cannot be ended before the model ends it, and has
  no budget.
- **Going on with a reply** its length had cut: the prompt ends with what
  was written of it, in its answer or in its reasoning.
- Streams the reply as valid UTF-8 text: a character split between two
  tokens is held back until complete, and each token is decoded after
  the ones before it, so that SentencePiece-style decoders keep the space
  before a word.
- Stops on one of the model's end tokens (from `config.json`, its
  `text_config` included,
  `generation_config.json` and the tokenizer's `eos_token`), at
  `max_tokens`, when the context window is full, or when the caller
  cancels, between two tokens. A conversation that does not fit in the
  context window is refused with `InferenceError::ContextTooLong`.
- Translates every library error into an `InferenceError`.

Each reply re-reads the whole conversation, 256 tokens at a time. Speed
measured on 2,048 tokens of Qwen2.5-0.5B in F16: 175 tokens/s by blocks of
512, 170 by 256, 148 by 128, and 141 all at once, whose memory grows with the
square of the length (15 GiB for 16,384 tokens).

### The families

One network of our own (`src/decoder`) runs them all, from a plan that
`families.rs` writes from `config.json`: where the norms stand, what the
heads share, how far back each layer looks, how the places are stretched
(`places.rs`: linear, Llama 3, YaRN, LongRoPE), dense layers or experts,
attention or gated delta network. candle-transformers has one network per
family, but most go wrong in long conversations
([ADR 0001](../../docs/adr/0001-safetensors-engine.md)).

| `model_type` | What sets it apart | Real model tried |
|---|---|---|
| `llama` | the one the others are described from | SmolLM2-135M-Instruct |
| `qwen2` | biases | Qwen2.5-0.5B-Instruct |
| `qwen3`, `qwen3_moe` | norms on the queries and keys; experts | Qwen3-0.6B |
| `qwen3_5`, `qwen3_5_text`, `qwen3_5_moe`, `qwen3_5_moe_text` | three layers out of four keep a table of fixed size | Qwen3.5-0.8B |
| `mistral`, `ministral3`, `mistral3`, `mixtral` | a sliding window for the first ones; YaRN; experts | Ministral-3-3B-Instruct-2512 |
| `phi3` | fused matrices, LongRoPE | Phi-4-mini-instruct |
| `smollm3` | a layer out of four told no place | SmolLM3-3B |
| `gemma2`, `gemma3`, `gemma3_text` | norms around each part, softcaps, sliding layers, F32 | none |
| `granite` | multipliers | none |
| `olmo2`, `olmo3` | norms after each part | none |
| `muse_glimmer` | gated heads, norms without weights | none |

Each family is compared with Hugging Face's transformers 5.27.1
(`src/reference.rs`) on a tiny network: read at once, in blocks, in F32 and
in the type it loads in, within 0.001 in F32. `src/testdata/reference/write.py`
writes the networks' settings and transformers' scores; the weights follow
from a formula on their names, so the files stay small. On 2026-12-25 the
names and sizes of the weights each network asks for were also compared, by
hand, with the headers of the uncompressed models of these families in the
census, and of Muse Glimmer 30B, Mixtral 8x7B, Gemma 2 and 3, Granite 3.3 and
Olmo 3: all are there, and none is left unread.

To add a family: its tiny network in `write.py`, which makes the tests of
`reference.rs` fail, a function in `families.rs`, and a real model in
`tests/families.rs`.

### Quantization at load

The task asked to expose quantization at load as a setting if the engine
could do it. candle cannot, for safetensors models: its quantized
models (`quantized_qwen2`, `quantized_llama`…) read only GGUF files, with
llama.cpp's tensor names. Quantizing would mean converting each family's
weights to those names in the adapter, which is the "convert to GGUF"
fallback of ADR 0001 by another road. So there is no such setting.

## Settings

`CandleSettings` is given to `CandleEngine::new` and applies to every
model the engine loads:

| Setting        | Default | Meaning                                                                                   |
|----------------|---------|-------------------------------------------------------------------------------------------|
| `context_size` | none    | Most tokens for one reply, conversation included; capped at the model's training length. None: the window that suits the model and the memory. |

### Threads: set `RAYON_NUM_THREADS`

candle runs the CPU work on a pool of its own, one thread per physical
core. But unless the environment variable `RAYON_NUM_THREADS` is set,
candle 0.11.1 counts the physical cores again, by reading
`/proc/cpuinfo`, before **every** matrix product: 156 µs a time, about
200 times per token. Measured on 2026-12-03 with Qwen2.5-0.5B-Instruct,
release build, AMD Ryzen AI 9 HX 370 (12 cores, 24 logical), greedy
decoding of 56 tokens:

| `RAYON_NUM_THREADS` | Writing the reply |
|---------------------|-------------------|
| not set             | 17.6 tokens/s     |
| 6                   | 39.6 tokens/s     |
| 8                   | 41.6 tokens/s     |
| 12                  | 40.4 tokens/s     |
| 24                  | 39.2 tokens/s     |

Any value removes the cost; the value itself matters little. This is what
ADR 0001 measured as "12 threads against the default 24". A program that
uses this crate should set `RAYON_NUM_THREADS` to its physical core
count before any thread starts (setting the environment later is not
sound); the crate cannot do it itself. The desktop app does it first
thing in `main`, unless the user set it (`startup_environment` in its
`system.rs`), and optimises candle's crates in development builds too
(the workspace's `Cargo.toml`), since unoptimised they write some 65
times slower.

The architectures it runs are listed in `SUPPORTED_ARCHITECTURES`, which
the desktop app passes to its catalogue to mark the repositories it
cannot run before they are downloaded.

## Cargo features

The crate builds for the CPU by default. Each GPU feature compiles candle
with that GPU backend:

| Feature | GPUs                     |
|---------|--------------------------|
| `cuda`  | NVIDIA, with CUDA        |
| `metal` | Apple, on macOS only     |

With a GPU feature, the engine takes the first GPU, and falls back to the
CPU with a warning in the log when there is none. A CUDA build links
NVIDIA's libraries (`libcublas`, `libcurand`, `libcudart`) dynamically:
it does not start on a machine without them. candle has no Vulkan or ROCm
backend, so AMD and Intel GPUs are not used (ADR 0001).

`just ci` builds the CPU version only, so it runs on any machine. The CUDA
build was compiled for the ADR, not run: there is no NVIDIA GPU here.

## Tests

`cargo test -p libria-candle` (or `just test`) needs no model:

- unit tests of each part: the folder checks, `config.json`, the network of
  each family (against transformers', by blocks against at once), far places
  in F16 against F32, the recommended sampling, the chat templates (those of
  real models, copied into `src/testdata`, Apache-2.0 or MIT), the
  end tokens, the memory estimate,
  the UTF-8 stream, the generation loop with a fake model, the sampler,
  the error translation;
- `tests/engine.rs` loads and runs tiny models that the tests write
  (`tests/support`): a Qwen2 network of a few thousand weights set to
  always write the same token, with a one-token-per-byte tokenizer. It
  checks max_tokens, end tokens, cancelling, the context window, each
  missing file, the memory check, which refusals keep the model
  loaded, and models whose numbers outgrow F16;
- `tests/contract.rs` runs the `InferenceEngine` contract of
  `libria-application`, the rules every engine follows. The rules that
  need a real chat model are ignored by default.

`tests/thinking_model.rs`, ignored, runs the rules of a model that thinks
on the one `LIBRIA_TEST_SAFETENSORS_THINKING_MODEL` names (`just
test-thinking`), such as DeepSeek-R1-Distill-Qwen-1.5B (3.6 GB, MIT
licence): about a minute, and 11 GB of memory at the peak. Qwen3-0.6B and
SmolLM3-3B pass too. Not Qwen3.5-0.8B: at the temperature of 0 these rules
ask for, so small a model goes round in circles once a near tie falls the
other way. Its scores are right: on the 278 tokens of a reply of
transformers, read one at a time, the network gives the same in F32, to the
third decimal; in F16 it is at most 0.07 away, with no drift, where
transformers in BF16 is 0.47 away.

`tests/families.rs`, ignored, chats with one small real model per family
(`just test-families`): two questions that follow each other, and for the
smallest a word to find 3,000 tokens back. `LIBRIA_TEST_SAFETENSORS_FAMILIES`
names the folder that holds them, each in a folder named as its repository.
All are open to all; 25 GB on disk, some three minutes, 8 GB of memory at a
time:

| Repository | Licence | Size |
|---|---|---|
| [HuggingFaceTB/SmolLM2-135M-Instruct](https://huggingface.co/HuggingFaceTB/SmolLM2-135M-Instruct) | Apache-2.0 | 0.3 GB |
| [Qwen/Qwen3-0.6B](https://huggingface.co/Qwen/Qwen3-0.6B) | Apache-2.0 | 1.5 GB |
| [Qwen/Qwen3.5-0.8B](https://huggingface.co/Qwen/Qwen3.5-0.8B) | Apache-2.0 | 1.8 GB |
| [HuggingFaceTB/SmolLM3-3B](https://huggingface.co/HuggingFaceTB/SmolLM3-3B) | Apache-2.0 | 6.2 GB |
| [microsoft/Phi-4-mini-instruct](https://huggingface.co/microsoft/Phi-4-mini-instruct) | MIT | 7.7 GB |
| [mistralai/Ministral-3-3B-Instruct-2512-BF16](https://huggingface.co/mistralai/Ministral-3-3B-Instruct-2512-BF16) | Apache-2.0 | 7.7 GB |

Each needs its `*.json` files, its `*.safetensors` and its
`chat_template.jinja` when it has one. `just test-families qwen3_5` runs those
of one family.

The other ignored tests need a small safetensors chat model; this one is
suggested:

- [Qwen2.5-0.5B-Instruct](https://huggingface.co/Qwen/Qwen2.5-0.5B-Instruct)
  (988 MB of BF16 weights, Apache-2.0 licence), the same model as
  `libria-llama-server`'s suggested GGUF file, so the two engines compare like
  for like. It replies well in French, so the tests also check a real
  stream with accents.

```sh
mkdir -p ~/models/Qwen2.5-0.5B-Instruct && cd ~/models/Qwen2.5-0.5B-Instruct
for file in config.json generation_config.json tokenizer.json tokenizer_config.json model.safetensors; do
  curl -L -O "https://huggingface.co/Qwen/Qwen2.5-0.5B-Instruct/resolve/main/$file"
done
sha256sum -c <<'EOF'
18e18afcaccafade98daf13a54092927904649e1dd4eba8299ab717d5d94ff45  config.json
e558847a8b4402616f1273797b015104dc266fe4b520056fca88823ba8f8ebe6  generation_config.json
c0382117ea329cdf097041132f6d735924b697924d6f6fc3945713e96ce87539  tokenizer.json
5b5d4f65d0acd3b2d56a35b56d374a36cbc1c8fa5cf3b3febbbfabf22f359583  tokenizer_config.json
fdf756fa7fcbe7404d5c60e26bff1a0c8b8aa1f72ced49e7dd0210fe288fb7fe  model.safetensors
EOF

LIBRIA_TEST_SAFETENSORS_MODEL=~/models/Qwen2.5-0.5B-Instruct just test-safetensors
```

`just test-safetensors` builds in release mode: unoptimised, candle
writes about 65 times slower, and the nine tests took 285 s instead of
4 s.
