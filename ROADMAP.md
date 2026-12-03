# Roadmap

Follow-ups agreed with the maintainer and not scheduled yet. Each one
says why it matters and, when it was discussed, the approach in mind.
The limitations of the current release are listed in the README's
[known limitations](README.md#known-limitations).

## Model support

Most models downloaded by 2026-12-03 did not work: the
[diagnosis](#diagnosis-downloaded-models-that-fail-2026-12-03) below
gives each reason, and the [prompts](#prompts) section has a task
prompt for each item, in the suggested order.

- **Leave out companion files, and refuse them by their header.** The
  file list offers vision projectors (`mmproj-….gguf`) as if they were
  models, and the library takes them; loading one fails as a generic
  `engine_failure` (diagnosis, point 1). Approach: as for the
  multi-token prediction heads, tell them apart by their name in
  `ModelFile` and leave them out of `list_model_files`; refuse them in
  libria-llama's pre-check by their header (`general.type` `mmproj`,
  architecture `clip`) with an error of their own. Also judge a file
  that holds no layer at all, such as the `per_layer_token_embd`
  companion of point 6, which the pre-check leaves to llama.cpp today.
- **Say why a model was refused.** llama.cpp only reports that loading
  failed (`NullResult`), so every refusal reaches the user as
  `engine_failure`; the reason is only in the log (diagnosis, points 1
  to 3 and 6). Approach: tell the cases apart in libria-llama without
  reading the log. From the header already read (`gguf_header.rs`): no
  `general.architecture` means not a language model, and a tensor type
  the bundled ggml does not know means an unsupported quantization.
  After a failed load, a load of the vocabulary only
  (`LlamaModelParams::with_vocab_only`) fails the same way on an
  unknown architecture (90 ms for Inkling 2) and passes on a known one
  (0.4 s for Qwen3.8-27B): unsupported architecture, named from
  `general.architecture`; if it passes, a damaged file or a lack of
  memory. Each case gets an `ErrorCode` of its own.
- **Warn before downloading what the engine cannot run.** The
  catalogue lists every repository tagged `gguf`, a video model or an
  unknown architecture included (diagnosis, points 2 and 3). The hub
  gives each repository's task (`pipeline_tag`) and GGUF architecture
  (`gguf.architecture`). Approach: compare the architecture with those
  the bundled llama.cpp knows, a list to keep in step with it since
  llama.cpp has no function that lists them, and mark or hide what
  cannot run. Later perhaps: read a file's header from the hub (an
  HTTP range request on its first megabytes) before downloading it.
- **Tell the model's reasoning from its answer.** Reasoning models
  (Qwen3.8, Ornith, Inkling 2) write their thinking before the answer.
  Today it is shown, stored and sent back as part of the answer, uses
  up `max_tokens` and fills the context window (diagnosis, point 4).
  Approach: a reply has an optional reasoning apart from its text,
  stored in a column of its own; the adapter splits the stream on the
  model's markers (`<think>`…`</think>` for Qwen); the chat screen
  folds the reasoning away; later turns send back only the answer.
- **Run the model's Jinja chat template when llama.cpp does not
  recognise it.** llama.cpp's built-in template engine only knows 54
  formats, found by their markers, so newer families are refused with
  `UnsupportedChatTemplate` (Gemma 4, whose turns are marked `<|turn>`
  and `<turn|>`, is the first one met; Inkling 2 the second, diagnosis
  point 2). Approach: in `libria-llama`,
  render `tokenizer.chat_template` with the pure-Rust `minijinja` crate
  when the built-in engine refuses it, as `llama-cpp-2`'s documentation
  suggests. To check: Python-style methods used by real templates
  (`.get()`, `tojson`, `dictsort`), the variables they expect
  (`messages`, `add_generation_prompt`, `bos_token`…), and tests on
  several real templates. `libria-candle` already runs Jinja templates
  with minijinja (`chat_template.rs`: `trim_blocks` and `lstrip_blocks`
  as in transformers, Python's methods, `raise_exception`, `tojson`,
  tested on Qwen2.5's template): share that code rather than write it
  again. Also decide what to send when two user
  messages follow each other, which many Jinja templates (Gemma,
  Mistral) refuse with `raise_exception`: a conversation ends with the
  user's message after a crash, an engine error or a stop before the
  first word, so the next message makes two in a row. llama.cpp's
  built-in engine accepts them. Even a template the built-in engine
  recognises can be laid out wrongly: Qwen3.8's is read as ChatML,
  without the reasoning instruction and the opening `<think>` its own
  template writes, and the 1-bit Qwen3.8-27B then answers nothing
  (diagnosis, point 5). So weigh running the Jinja template first, the
  built-in engine as the fallback. Real templates also use
  `{% generation %}` (a Hugging Face extension), `tojson` with
  arguments, `namespace` and `{% set %}…{% endset %}`, and read
  `enable_thinking`, `reasoning_effort` and `preserve_thinking`.
- **Support newer architectures by updating `llama-cpp-2`.** The
  llama.cpp bundled by `llama-cpp-2` 0.1.161 does not know `lfm3`
  (LFM3 models fail with `unknown model architecture`) nor
  `inkling2_loop` (Inkling 2, diagnosis point 2). llama.cpp knows
  `lfm3` since v0.9.0, and the main branch of `llama-cpp-rs` bundles that
  version since 2026-11-11 (commit d94c594), but no release includes it
  yet. Inkling 2 came to llama.cpp later (2026-11-15, with fixes until
  2026-11-19), so not even that branch has it.
  Update once a release does, and re-run `just test-model`.
  Depending on a git revision instead was set aside: it needs a git
  source allowed in `deny.toml` and ships unreleased code.
- **Flag coarse quantizations.** The file list gives each file its size
  and its fit in memory, but nothing says how much the model loses:
  the 1-bit Qwen3.8-27B `UD-IQ1_S` answers nothing where the 2-bit
  `UD-Q2_K_XL` answers well (diagnosis, point 5). Approach: a rough
  quality level per quantization, read from its label (bits per
  weight), a mark on the coarse ones, and one file suggested: the
  finest that fits in memory.
- **Download models split into several files.** Large models are
  published as parts named `…-00001-of-00003.gguf`, which llama.cpp
  loads from the first part once all are side by side. The catalogue's
  file list leaves the parts out (`ModelFile::is_split_part`), since one
  part alone cannot be loaded. Approach: list a split model as one
  choice, its size the sum of its parts, download every part, and add
  the first one to the library once all are complete. In the four
  Qwen3.8-Flash-Next repositories every quantization is split, so the
  vision projector was the only choice left, and it looked like the
  model (diagnosis, point 1). The sum of the parts must decide the fit
  in memory: Qwen3.8-Flash-Next takes 67 GB at its smallest (point 6).
- **GPU in the desktop app.** `libria-llama` has `cuda` and `vulkan`
  features, but `libria-desktop` does not forward them, so the app runs
  on the CPU. Forward them as features of the desktop crate (Vulkan is
  the path for the maintainer's AMD integrated GPU).

## Safetensors models

[ADR 0001](docs/adr/0001-safetensors-engine.md) chose candle to run
them; the spike that backs it is on the `spike/safetensors` branch
(`spikes/candle-chat`).

- **Run safetensors models in the desktop app.** `libria-candle` runs
  them (ADR 0001) behind `InferenceEngine`, with a closed list of
  architectures (`qwen2` so far), the chat template run by minijinja and
  a memory check before loading; the desktop app does not register it
  yet, since the library cannot hold a folder before "Models that are
  folders". What is left, with that item: register `CandleEngine` for
  `ModelFormat::Safetensors` in `system.rs`, given `MachineMemory`; have
  `main.rs` set `RAYON_NUM_THREADS` to the physical core count in its
  unsafe block, before any thread starts, since candle 0.11.1 otherwise
  recounts the cores before every matrix product and writes at half
  speed (17.6 tokens a second against 40 for Qwen2.5-0.5B; this, not the
  thread count, is what ADR 0001 measured as 12 threads against 24);
  optimise candle's crates in development builds, as `sha2` is, since
  unoptimised it writes some 65 times slower under `just dev`; count the
  weights in F16 in the memory-fit estimate of the file list; tell the
  user that such a model runs about four times slower than its Q4_K_M
  GGUF on the CPU. Then one family at a time beyond `qwen2`, each with a
  real-model test. LoRA adapters (milestone 6) are merged at load time,
  as the spike does.
- **Models that are folders.** A safetensors model is a folder:
  `config.json`, `tokenizer.json`, `tokenizer_config.json`,
  `generation_config.json`, and its weights in one or more
  `*.safetensors` files (with `model.safetensors.index.json` when
  split). The library, the catalogue's file list and the downloads are
  built around one file per model. Approach: `ModelFormat` gains a
  safetensors variant, told by the folder's files rather than by the
  first bytes of one; the catalogue lists a repository's safetensors
  model as one choice, its size the sum of its weights; a download
  fetches every file and adds the folder to the library once all are
  complete with their checksums; import takes a folder. Shares its
  mechanism with "Download models split into several files".

## Performance

- **Keep one llama.cpp context per conversation.** Each reply opens a
  fresh context and has the model re-read the whole conversation before
  its first word, so the wait grows with the conversation. Measured on
  2026-12-01: Qwen2.5-0.5B-Instruct Q4_K_M, release build, CPU only (AMD
  Ryzen AI 9 HX 370), time from the request to the first chunk, median
  of three:

  | Conversation | 4 threads (llama.cpp's default, used then)  | 12 threads |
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
  to disk between turns, are the options to weigh. Measured with a
  throwaway test that times `generate` with `max_tokens` set to 1; it
  was not kept. The engine has run on one thread per physical core
  since 2026-12-03. On a larger model the wait is far longer:
  Qwen3.8-27B `UD-Q2_K_XL` (9.9 GB) reads 24 tokens a second with 12
  threads, so a 3,000-token conversation waits about two minutes
  before the first word of each reply.

## Conversations

- **Tell a reply cut by a limit from a finished one.** When generation
  stops at `max_tokens` or because the context window is full, the port
  returns `Ok` and the reply is recorded as complete. Have
  `InferenceEngine::generate` return why it stopped, and record such a
  reply as interrupted.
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

- **Log a panicked command.** `in_blocking_pool` in
  `src-tauri/src/commands.rs` turns a panic into `internal` without
  logging it; the default panic hook prints it, but not through the log.
- **Small clean-ups.** The field's 220 px limit is written twice in
  `Composer.svelte` (script and CSS); the comment above the field's
  auto-grow effect only restates the code.
- **Duplicate crates.** `cargo deny` warns about some twenty crates
  present in two versions, all in Tauri's dependency tree; revisit after
  the Tauri update. `hf-hub` (in `libria-hub`) adds seven more, mostly
  for other platforms (`core-foundation`, `jni`, `wasi`).

## Diagnosis: downloaded models that fail (2026-12-03)

Ten files had been downloaded from the catalogue into `models-dev/`.
One works (Qwen3.8-27B `UD-Q2_K_XL`, with the reasoning problems of
point 4), one loads but answers nothing, and eight cannot be used at
all; two more downloads were on their way to the same fate. Each file
was checked by reading its GGUF header and by loading it with the
bundled llama.cpp (`llama-cpp-2` 0.1.161), its log on standard error,
through a throwaway example that was not kept. Every refusal reaches
the user as the same `engine_failure`.

1. **Vision projectors offered as models.** Six `mmproj-….gguf` files
   (5.8 GB: five of Qwen3.8-Flash-Next, one of Inkling 2) are the image
   encoders that go with a model: `general.architecture` is `clip` and
   `general.type` is `mmproj`. llama.cpp refuses them: "CLIP cannot be
   used as main model, use it with --mmproj instead". In the four
   Qwen3.8-Flash-Next repositories the projector was the only choice
   the file list left, since every quantization of the model is split
   into parts and the multi-token prediction heads are left out: it
   looked like the model itself.
2. **An architecture the bundled llama.cpp does not know.**
   Inkling-2-Mini `UD-IQ1_S` and `UD-IQ1_M` (15.8 GB), architecture
   `inkling2_loop`: "unknown model architecture: 'inkling2_loop'".
   llama.cpp supports Inkling 2 since 2026-11-15; no `llama-cpp-2`
   release bundles it yet. Its chat template (`<|message_user|>`…) is
   unknown to llama.cpp's built-in template engine, even upstream, so
   it will also need the Jinja template once the architecture loads.
3. **Not a language model.** `unsloth/MiniMax-H3-GGUF` holds a video
   and audio generation model for stable-diffusion.cpp (hub task
   `image-text-to-video`): GGUF files with no metadata at all, not even
   `general.architecture`, and tensors such as
   `blocks.0.attn.qkv_proj.weight` or `video_patch_proj.weight`. Two of
   them, 29.5 GB in all, were queued for download. The catalogue lists
   every repository tagged `gguf`, whatever its task.
4. **Reasoning models treated as plain chat.** Qwen3.8-27B
   (architecture `qwen35`) thinks before it answers, as do
   Ornith-1.5-9B (same family) and Inkling 2. Its replies start with
   `<think>`, and the reasoning is shown, stored and sent back to the
   model as part of the answer. In the conversation kept in
   libria-dev.db, the second reply (7,934 characters) stopped at
   `max_tokens`, exactly 2,048 tokens, before its answer, so the user
   wrote "continue et termine le script"; the third stopped when the
   4,096-token window was full, and the conversation now takes 4,101
   tokens, so the next message cannot fit. At about 5 tokens a second
   on this CPU, a long reasoning also means minutes before the answer.
5. **A quantization too coarse, laid out the wrong way.** Qwen3.8-27B
   `UD-IQ1_S` (1-bit, 6.2 GB) loads, then writes `<think>`, `</think>`
   and stops: an empty answer, three tries out of three with the app's
   sampling (top_p 0.95, temperature 0.8). llama.cpp's built-in engine
   lays the prompt out as ChatML, without the reasoning instruction and
   the opening `<think>` that the model's own template writes; with
   that layout it answered once out of two tries ("I can't do that."
   the other time). The 2-bit `UD-Q2_K_XL` copes with ChatML.
6. **A model out of reach of this machine.** Qwen3.8-Flash-Next
   (architecture `qwen4exp`, known) has 177 billion parameters: 67 GB
   at its smallest quantization, split into parts, more than the
   machine's 62 GB of memory. The single-file "Gyro" quantizations of
   `agentionai/Qwen3.8-Flash-Next-Gyro-GGUF` use tensor types numbered
   145 to 149, which no llama.cpp knows (the bundled one stops at 42),
   and their `noPLE` files leave out the per-layer embedding table,
   published apart as a 28.8 GB file that holds only
   `per_layer_token_embd`.

Not a failure: Ornith-1.5-9B `BF16` (10.7 of 18.4 GB downloaded),
architecture `qwen35`, should load once complete; point 4 applies to
it.

## Prompts

Task prompts for the model-support items, ready to paste, in the
suggested order. They rely on CLAUDE.md for the method and the
definition of done. Remove a prompt along with its item.

### 1. Leave out companion files

```text
Task: stop offering and loading GGUF files that are not chat models
but companions of one, starting with vision projectors (ROADMAP.md,
item "Leave out companion files", diagnosis point 1).

Context: six `mmproj-….gguf` files (5.8 GB) came from the catalogue
into the library; loading one fails as a generic `engine_failure`,
llama.cpp logging "CLIP cannot be used as main model". Their header
has `general.architecture` = "clip" and `general.type` = "mmproj".
Publishers name them `mmproj…` (`mmproj-F16.gguf`,
`mmproj-Qwen3.8-Flash-Next-BF16.gguf`), as llama.cpp's tools do.
Multi-token prediction heads are already handled this way: follow
`ModelFile::is_multi_token_prediction_head`, `list_model_files` and
libria-llama's `model_file.rs`.

Wanted:
1. Domain: `ModelFile` tells a vision projector by its name (a file
   name starting with "mmproj", any case, in any folder), and
   `list_model_files` leaves it out.
2. libria-llama: `check_gguf_file` refuses a file whose `general.type`
   is "mmproj" or whose architecture is "clip", before llama.cpp reads
   it, with a new `InferenceError` variant, its own `ErrorCode`
   (mirrored in api.ts) and English and French messages saying the
   file is the image part of a model and cannot chat alone.
3. A file whose header gives a `block_count` but holds no layer tensor
   at all, only `per_layer_token_embd` (the 28.8 GB companion of the
   "Gyro" quantizations, diagnosis point 6): `lacks_layers` answers
   "not judged" today when no `blk.` tensor is present. Mind T5,
   whose layers are named `enc.blk.…` and `dec.blk.…`.

Out of scope: using projectors for images, removing the files already
in the library (the user does it), the catalogue's repository-level
checks (item "Warn before downloading").

Ask me before coding: the variant's name and the messages; whether
point 3 is an incomplete model or "not a chat model"; whether import
(`ModelLibrary::import`, which only checks the GGUF signature, in
libria-store) should refuse these files too, which means sharing the
header reader that lives in libria-llama.
```

### 2. Say why a model was refused

```text
Task: when a model cannot be loaded, tell the user why instead of the
generic `engine_failure` (ROADMAP.md, item "Say why a model was
refused", diagnosis points 1 to 3 and 6).

Context: every refusal comes back from `LlamaModel::load_from_file` as
the same `NullResult` (errors.rs); the reason is only in llama.cpp's
log. Reasons met on real files:
- unknown architecture, Inkling 2: "unknown model architecture:
  'inkling2_loop'";
- vision projector: "CLIP cannot be used as main model" (item 1 may
  have handled it first);
- not a language model: MiniMax-H3's video model, a GGUF with no
  metadata at all;
- tensor types the bundled ggml does not know: numbers 145 to 149 in
  the "Gyro" files; the bundled ggml stops at 42 (`GGML_TYPE_COUNT`
  is 43), upstream adds 43 (`F8_E4M3`);
- damaged or truncated file; not enough memory.

Measured on 2026-12-03: a load with
`LlamaModelParams::with_vocab_only(true)` reads the header and the
vocabulary but no weight. It fails the same way on an unknown
architecture (90 ms for Inkling 2) or a projector (6 ms) and passes on
a supported model (0.4 s for Qwen3.8-27B). With the header already
read in `gguf_header.rs`, the adapter can tell the cases apart
without parsing the log:
- no `general.architecture`: not a language model;
- a tensor type number the bundled ggml does not know: unsupported
  quantization (the header reader skips the types today; see whether
  llama-cpp-2 exposes the count: depending on llama-cpp-sys-2 directly
  would be a new dependency);
- the full load fails, then the vocabulary-only load fails too:
  unsupported architecture, named from `general.architecture`;
- the vocabulary-only load passes: damaged file or not enough memory,
  one code as today unless you find a reliable way to tell them apart.

Wanted: new `InferenceError` variants and `ErrorCode`s (the
unsupported architecture carries its name), English and French
messages, tests first with GGUF headers built by `GgufBytes`
(test_files.rs). Keep the README's "Which models load" section in
line.

Ask me before coding: the variants' names and messages; whether the
vocabulary-only load runs only after a failed full load (no cost when
loading succeeds; my preference unless you see a reason) or before
every load.
Out of scope: checks before download (item 3), marking unusable models
in the library before they are loaded (list it as a follow-up).
```

### 3. Warn before downloading what the engine cannot run

```text
Task: show in the catalogue, before any download, whether a
repository holds a chat model this version of LibrIA can run
(ROADMAP.md, item "Warn before downloading", diagnosis points 2 and 3).

Context: the search asks the hub for every repository tagged "gguf"
(`HubCatalog::fetch_models`, `.filter("gguf")`). Met on real ones:
- `unsloth/MiniMax-H3-GGUF`: a video model for stable-diffusion.cpp,
  `pipeline_tag` "image-text-to-video", tags "video-generation" and
  "stable-diffusion.cpp", no `gguf.architecture`; 29.5 GB were queued;
- `unsloth/Inkling-2-Mini-GGUF`: `gguf.architecture` "inkling2_loop",
  unknown to the bundled llama.cpp; 15.8 GB were downloaded.
hf-hub's `ModelInfo` has `pipeline_tag` and `gguf` (a JSON value with
`architecture`, `total` parameters, `context_length`, even
`chat_template`). Check whether `full(true)` fills `gguf` in search
results or whether `expand[]=gguf` is needed: a raw query with
`expand[]=gguf&expand[]=pipeline_tag` returned both on 2026-12-03.
A good chat model can lack `pipeline_tag` (`unsloth/Qwen3.8-27B-GGUF`
has none), so a missing tag must not count against a repository.

Wanted:
1. `RemoteModel` carries the repository's architecture and task when
   the hub gives them (domain types; no hf-hub type leaves the
   adapter).
2. The inference side says which architectures it runs. llama.cpp has
   no function that lists them: the list is `LLM_ARCH_NAMES` in the
   bundled `llama.cpp/src/llama-arch.cpp` (in llama-cpp-sys-2's
   sources). Propose how libria-llama keeps a copy in step with it
   (for example a test that compares the two, finding the sources
   through `cargo metadata`), and how the application reaches it (a
   port, or a method of `InferenceEngine`) without the catalogue
   depending on libria-llama.
3. The models screen marks a repository whose architecture is unknown
   ("needs a newer LibrIA") or whose task is not text generation, and
   its files' download button says so (i18n).

Ask me before coding: hide or mark; where the list of architectures
lives and how it stays up to date; whether to also read each file's
header from the hub before downloading it (an HTTP range request on
its first megabytes would catch the projectors, the unknown tensor
types and the missing layers too, at the cost of one request per file
and a header reader shared by libria-hub and libria-llama).
```

### 4. Tell the model's reasoning from its answer

```text
Task: show a reasoning model's thinking apart from its answer, and
stop it from using up the reply's budget and the conversation's
context (ROADMAP.md, item "Tell the model's reasoning from its
answer", diagnosis point 4).

Context: Qwen3.8-27B (architecture `qwen35`), Ornith-1.5-9B (same
family) and Inkling 2 think before they answer. With Qwen3.8-27B
`UD-Q2_K_XL` the stored replies (libria-dev.db) start with "<think>"
and run to 5,600 to 7,900 characters, reasoning and answer in one
text. The second reply of one conversation stopped at `max_tokens`
(2,048 tokens) before its answer; the third stopped when the
4,096-token window was full, and the conversation now takes 4,101
tokens, so the next message cannot fit. The model writes about 5
tokens a second on this CPU.
Qwen3.8's own template (`tokenizer.chat_template` in the file) wraps
the reasoning as "<think>\n…\n</think>\n\n", reads earlier reasoning
from a separate `reasoning_content` field, keeps it in later turns
unless `preserve_thinking` is false, and can turn thinking off
(`enable_thinking`). llama.cpp's built-in layout, used today, does
none of that, and the model writes "<think>" itself. Inkling 2 marks
its reasoning `<|content_thinking|>` instead.

Wanted, to agree with me before coding:
- the domain: a reply has an optional reasoning apart from its text,
  stored in its own column (a new migration script);
- the adapter tells reasoning from answer while streaming, from the
  markers the model uses (Qwen's `<think>`/`</think>` first; how to
  find them for other models: the template, the vocabulary, a list?),
  and `ReplyListener` hears which part each chunk belongs to;
- the chat screen streams the reasoning folded away above the answer
  (i18n);
- later turns send back only the answer, which also keeps the context
  small.

Ask me before coding: the shape of a reply with reasoning in the
domain; whether the reasoning counts against `max_tokens`; whether to
send it back. Related items: "Tell a reply cut by a limit from a
finished one", "Editable generation settings", and the Jinja item,
which would let the user turn thinking off.
```

### 5. Run the model's Jinja chat template

```text
Task: lay out the conversation with the model's own Jinja chat
template (ROADMAP.md, item "Run the model's Jinja chat template when
llama.cpp does not recognise it": read it first).

Evidence since the item was written (diagnosis points 2 and 5):
- a template the built-in engine recognises can still be laid out
  wrongly: Qwen3.8's is read as ChatML, which leaves out the reasoning
  instruction and the opening "<think>\n" of the real template. The
  1-bit Qwen3.8-27B `UD-IQ1_S` then closes its reasoning at once and
  answers nothing (3 tries out of 3); given the real template's layout
  it answered (1 try out of 2). Decide whether the Jinja template comes
  first and the built-in engine is the fallback, rather than the
  reverse;
- Inkling 2's template is unknown to the built-in engine, even
  upstream. It uses `{% generation %}…{% endgeneration %}` (a Hugging
  Face extension), `tojson(sort_keys=true, separators=(",", ":"))`,
  `dictsort(case_sensitive=true)`, `namespace`,
  `{% set x %}…{% endset %}` and `raise_exception`, and it never opens
  the assistant's turn itself;
- templates read more than `messages` and `add_generation_prompt`:
  `enable_thinking`, `reasoning_effort`, `preserve_thinking`,
  `bos_token`, `tools`.
Gemma 4 stays the first case met. The real templates are in the GGUF
files of models-dev/ (`tokenizer.chat_template`); test on several.
`minijinja` is a new dependency: its licence, `cargo deny`, and its
current docs for the features above come first.

Ask me before coding: Jinja first or built-in first; what to do with
two user messages in a row; which variables to pass, with what values.
```

### 6. Flag coarse quantizations

```text
Task: in a repository's file list, help the user avoid quantizations
too coarse to answer well, and suggest the best file that fits in
memory (ROADMAP.md, item "Flag coarse quantizations", diagnosis
point 5).

Context: Qwen3.8-27B `UD-IQ1_S` (1-bit, 6.2 GB) loads but answered
nothing in 3 tries, where `UD-Q2_K_XL` (9.9 GB) answers well. The list
(`list_model_files`, `FileChoice`) gives each file its size and its
fit in memory (`MemoryFit`), and the domain reads the quantization
from the file name (`Quantization`, quantization.rs), but nothing says
how much precision a file gives up.

Wanted: the domain gives a quantization a rough quality level from its
label (1-bit: `IQ1_*`, `TQ1_0`; 2-bit; 3 to 4 bits; 5 bits and more;
floats); the list marks the coarse files and suggests one file, the
finest that fits in memory; the models screen shows both (i18n).

Ask me before coding: the levels and their names; whether Unsloth's
"UD-" dynamic quantizations count one level up; what to suggest when
nothing fits.
```

### 7. Update llama-cpp-2 for newer architectures

```text
Task: update `llama-cpp-2` so that the bundled llama.cpp knows newer
architectures (ROADMAP.md, item "Support newer architectures by
updating llama-cpp-2").

First check, and stop if it fails: a published release of
`llama-cpp-2` (0.1.161 on 2026-12-03) bundles a llama.cpp that knows
`lfm3` and `inkling2_loop` (see `llama.cpp/src/llama-arch.cpp` in the
llama-cpp-sys-2 package). Inkling 2 reached llama.cpp on 2026-11-15,
with fixes until 2026-11-19 (attention mask, #32429), so the release
must bundle a llama.cpp from 2026-11-19 or later. If none does, tell me
which llama.cpp revision the latest release bundles, and stop.

Then: update, read the changelog for API changes, keep `just ci`
green, run `just test-model`, and retry the Inkling-2-Mini files of
models-dev/: do they load, and is their chat template accepted (the
built-in engine does not know it: see the Jinja item)? Update the
README's "Which models load" section and this item.
```

### 8. Download models split into several files

```text
Task: download a model split into several files (ROADMAP.md, item
"Download models split into several files": read it first).

Note from the diagnosis (points 1 and 6): in the four
Qwen3.8-Flash-Next repositories every quantization is split, so the
file list showed only the vision projector, which looked like the
model. A split model can also be far larger than the machine:
Qwen3.8-Flash-Next takes 67 GB at its smallest, more than this
machine's 62 GB, so the size shown and the fit in memory must use the
sum of the parts. The first part of an Unsloth split model is only a
few megabytes (its header), the weights being in the later parts.

Ask me before coding: how a split model appears in the file list, the
downloads and the library (one entry, or one per part); what happens
when one part fails or is paused; how removing it deletes every part.
```
