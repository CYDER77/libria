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

- **Flag coarse quantizations.** The file list gives each file its size
  and its fit in memory, and since task 4b.6 warns about those of 2 bits
  or less, but does not say how much a model loses, nor which file to
  choose:
  the 1-bit Qwen3.8-27B `UD-IQ1_S`, laid out with its own template,
  answers a simple question but may reason at length without ever
  answering (ADR 0002), where the 2-bit `UD-Q2_K_XL` answers well.
  Approach: a rough quality level per quantization, read from its label
  (bits per weight), a mark on the coarse ones, and one file suggested:
  the finest that fits in memory.
- **Download models split into several files.** Large models are
  published as parts named `…-00001-of-00003.gguf`, which llama.cpp
  loads from the first part once all are side by side. The file list shows
  such a model greyed, "split into several files"
  (`CandidateForm::Split`), since one part alone cannot be loaded. The
  check made while downloading already reads each part's header
  (`FileJudge::part_refusal`), but no real download has several GGUF files
  yet. Approach: list a split model as one
  choice, its size the sum of its parts, download every part, and add
  the first one to the library once all are complete. In the four
  Qwen3.8-Flash-Next repositories every quantization is split, so the
  vision projector was the only choice left, and it looked like the
  model (diagnosis, point 1). The sum of the parts must decide the fit
  in memory: Qwen3.8-Flash-Next takes 67 GB at its smallest (point 6).
  The mechanism exists since safetensors models: a `ModelPackage` is a
  main file and the others downloaded with it, all or nothing, its size
  and its fit counted over all of them.

## The GGUF engine: llama-server

[ADR 0002](docs/adr/0002-gguf-engine-llama-server.md) chose llama.cpp's
own server to run GGUF models. Since task 4b.4 (2026-12-23) the desktop app
runs them with it, through `libria-llama-server`, and `libria-llama` and
`llama-cpp-2` are gone. It settled these items:

- *Run the model's Jinja chat template*: the server runs the template of
  the model's file with its own Jinja engine. It reads those of Gemma 4,
  Inkling 2 and Qwen3.8, and refuses at load one it cannot apply
  (`UnsupportedChatTemplate`).
- *Keep one llama.cpp context per conversation*: the server keeps what it
  has read of a conversation, so the next reply reads only the new
  messages (0.06 s to the first word instead of 3.6 s after 3,350 tokens,
  Qwen2.5-0.5B on the CPU; 0.5 s instead of 21 s for Qwen3.8-27B on
  Vulkan). It sets the conversations before aside, in 2 GiB at most.
- *Support newer architectures by updating `llama-cpp-2`*: the build of
  llama.cpp is pinned in `engines/llama-server.toml` and updated from
  llama.cpp's own releases, without waiting for a crate
  ([how](tools/engine/README.md#updating-llamacpp)). `b13368` knows LFM3
  and Inkling 2.
- *GPU in the desktop app*: the Vulkan engine is the usual one on Linux and
  Windows. It holds the GPU backend as a library it loads when it can, and
  runs on the processor otherwise, so nothing is chosen when LibrIA is
  compiled. Safetensors models still run on the processor.

What is left:

- **Cancel while the model reads the conversation.** A reply can only be
  stopped between two pieces of text (`on_chunk`), so not before the first
  word: 21 s for a conversation of 3,350 tokens on Qwen3.8-27B (Vulkan).
  Closing the connection does stop the server, so what lacks is a way to
  ask: the server's signs of life, every 10 seconds, are too rare to serve
  as the moment to check. Approach: a cancel signal the engine looks at
  while it waits, as downloads have.
- **Run the engine on Windows.** The Job Object that ends the server with
  the app compiles but was never run, and an app that ends between the
  server's start and its entry in the job leaves it behind. To check on a
  real machine: no orphan after a kill, no console window, the Visual C++
  libraries the archive lacks.
- **Run the engine on an NVIDIA GPU.** Neither the official CUDA archive
  nor `just build-engine cuda` was run: no machine with CUDA was at hand.
- **End the server with the app on macOS.** Nothing there kills a child
  with its parent, so the adapter refuses to start the server rather than
  risk one left behind with gigabytes of memory. Until then no GGUF model
  runs on macOS. To look into: a small process of LibrIA's between the
  two, which watches the app (a pipe that closes, or `kqueue`) and stops
  the server.
- **Close the port's short race.** The app picks a free port, releases it
  and gives it to the server; another program could take it in between.
  The load then fails, but the program could answer first. `--port 0` lets
  the server pick, and closes the race, but the port must then be read in
  its log, whose words may change with a build.
- **Ship the engine with the app** (milestone 5). The app looks for the
  server in the `engines/installed` folder of the sources it was built from
  (`INSTALLED_ENGINES`, system.rs), a path compiled into it, and trusts the
  checksum written beside it. An installer must carry the engine, and the
  app its checksum.
- **Ship the engine's licences.** An installer must carry the notices of
  what the engine contains, which `cargo deny` does not see.
  `engines/llama-server.toml` lists the software and its licences for each
  archive; the texts are still to be gathered from the sources at the
  pinned commit, and checked at each update.

## Safetensors models

[ADR 0001](docs/adr/0001-safetensors-engine.md) chose candle to run
them; the spike that backs it is on the `spike/safetensors` branch
(`spikes/candle-chat`).

- **Support more architectures in safetensors.** `libria-candle` runs
  `qwen2` only (`SUPPORTED_ARCHITECTURES`); the catalogue greys the
  others with their architecture, and the engine refuses them at load. Add
  one family at a time, each with a real-model test. LoRA adapters
  (milestone 6) are merged at load time, as the spike does.
- **End a safetensors model's reasoning early.** With candle, a model that
  thinks may spend its whole reply on it: there is no reasoning budget and
  no "Skip to the answer" button, which GGUF models have. Approach: the
  engine writes the end mark itself (`</think>`, after a sentence that
  says so, as `END_OF_REASONING` does for llama-server), when asked
  (`NextStep::EndReasoning`) or once the budget is spent, then lets the
  model go on; `thinking_controls` then says that it can be ended, and the
  menu of the longest reasoning appears with it.
- **Count F32 weights at F16 in the memory fit.** The file list
  estimates a safetensors model's memory from its weights as stored, but
  candle converts them to F16 at load: a model stored in F32 (rare among
  chat models, most are BF16) is said to need twice what it does.
  Approach: read `torch_dtype` from `config.json`, which the hub gives
  with `config=true`, and halve the weights of an F32 model.
- **Drop our own Qwen2 network** (`libria-candle`'s `qwen2.rs`) once candle
  reads a conversation in blocks in F16 and places the tokens in F32
  ([ADR 0001](docs/adr/0001-safetensors-engine.md)). Both defects are still
  to be reported upstream.
- **Read a conversation faster on the CPU.** candle reads some 2.3 times
  faster in F32 than in F16, but writes 1.5 times slower, for twice the
  memory. Worth a try where the memory allows it.

## Conversations

- **Editable generation settings.** The temperature, top-p and longest reply
  are those that suit the model (task 4b.8), shown in My models but not
  editable. What is missing is the screen and a place to keep the choices:
  the domain's `ReplyChoices` already replaces the model's values, and the
  worker holds one (`Coordinator::choices`), empty for now. To add with it:
  - top-k and min-p, which `ReplyChoices` does not hold;
  - a limit on the context window, for who would rather keep the memory:
    Qwen3.8's takes 16 GiB as soon as it loads.
- **Apply every recommended setting.** A model may also recommend a
  repetition penalty (Qwen2.5's `generation_config.json` does), and a
  safetensors one a min-p. llama-server applies those of a GGUF file, but
  the repetition penalty is not shown; `libria-candle` applies neither.

## Desktop app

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
through a throwaway example that was not kept. Every refusal reached
the user as the same `engine_failure`.

What task 4b.4 changed (2026-12-23), with llama-server `b13368`: the files
of point 1 are refused with their reason as they are imported or loaded,
and since task 4b.5 Discover no longer offers them;
those of point 2 load and answer; those of point 3, whose header names no
architecture, are refused as no chat model; the model of point 5 answers
a simple question, its own template being used. Since task 4b.5 the files
of point 6 are refused with their reason too, before the server starts:
the "Gyro" ones for their tensor types, the table of embeddings as a
companion file, and a model that cannot fit with the memory it needs.
Since task 4b.6 the files refused are no longer downloaded: Discover greys
those the hub tells enough of, and the first megabytes of the others stop
their download.
Since task 4b.7 (2026-12-23) the reasoning of point 4 is kept and shown
apart from the answer, has a budget (half the reply at first, a length the
user chooses since 2026-12-24), and is sent back
only to a model whose template reads it, while there is room; a reply cut
by a limit says so, and can go on.
Since task 4b.8 (2026-12-24) the window of point 4 is the model's own,
shortened only to leave a tenth of the memory free: 262,144 tokens for
Qwen3.8 on this machine, in place of 4,096. The conversation kept in
libria-dev.db goes on, tried on a copy of it. The 1-bit file of point 5 still
stops without a word on it now and then (3 tries out of 28), whatever the
window.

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

### 1. Flag coarse quantizations

```text
Task: in a repository's file list, help the user avoid quantizations
too coarse to answer well, and suggest the best file that fits in
memory (ROADMAP.md, item "Flag coarse quantizations", diagnosis
point 5).

Context: Qwen3.8-27B `UD-IQ1_S` (1-bit, 6.2 GB) answers a simple
question but sometimes reasons at length without ever answering, where `UD-Q2_K_XL` (9.9 GB) answers well. The list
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

### 2. Download models split into several files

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
