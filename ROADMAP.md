# Roadmap

Follow-ups agreed with the maintainer and not scheduled yet. Each one
says why it matters and, when it was discussed, the approach in mind.
The limitations of the current release are listed in the README's
[known limitations](README.md#known-limitations).

## Model support

Most models downloaded by 2026-12-03 did not work: the
[diagnosis](#diagnosis-downloaded-models-that-fail-2026-12-03) below
gives each reason. The follow-ups it led to are done.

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

- **Support more architectures in safetensors.** `libria-candle` runs 21
  (`SUPPORTED_ARCHITECTURES`). Left out, by how often the census meets them:
  `nemotron_h` (Mamba layers), then `gpt_oss`, `qwen3_next`, `deepseek_v3`,
  `gemma4`. Qwen4 (`qwen4_moe`) is another network altogether (a table of
  word groups, several streams between layers, an indexed attention) and
  takes 112 GB in F16: worth it only once safetensors weights can be
  compressed at load. LoRA adapters (milestone 6) are merged at load time,
  as the spike does.
- **Chat with a real model of the families only compared with transformers**:
  Gemma 2 and 3 (their licence must be accepted), Granite, OLMo, Mixtral,
  Qwen3's and Qwen3.5's experts, and Muse Glimmer (60 GB in F16, more than
  this machine has).
- **Find the safetensors models that also read images in Discover.** The
  search asks the hub for `text-generation` alone, and the hub files
  Ministral 3, Gemma 3 or Qwen3.5 under `image-text-to-text`, which it cannot
  be asked for in the same request. Approach: two searches merged, or the
  filter the GGUF search applies page by page.
- **End a safetensors model's reasoning early.** With candle, a model that
  thinks may spend its whole reply on it: there is no reasoning budget and
  no "Skip to the answer" button, which GGUF models have. Approach: the
  engine writes the end mark itself (`</think>`, after a sentence that
  says so, as `END_OF_REASONING` does for llama-server), when asked
  (`NextStep::EndReasoning`) or once the budget is spent, then lets the
  model go on; `thinking_controls` then says that it can be ended, and the
  menu of the longest reasoning appears with it.
- **Refuse, or read, the uncompressed weights MLX exports.** Its Qwen3.5
  files hold a convolution the other way round (`Ornith-1.5-9B-MLX`): the
  catalogue finds the model usable, and it is refused only once downloaded.
- **Tell candle of the defects of its networks** listed in
  [ADR 0001](docs/adr/0001-safetensors-engine.md): places counted in F16, a
  mask of another type on the second block, settings of Gemma 3 left out.
- **Tell a model the date where the user is.** The chat templates that write
  the date get Greenwich's: the `Clock` port tells no time zone.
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
Since task 4b.9 (2026-12-24) a split model is one choice: the thirteen
quantizations of Qwen3.8-Flash-Next (points 1 and 6) are listed, each too
large for this machine with all its parts. The file list says how much of the
model each file keeps, warns of those under 2.75 bits per weight (point 5),
and suggests the finest that fits.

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
