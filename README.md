# LibrIA

LibrIA is an open-source desktop app to chat with large language models
running locally. You pick a model (a GGUF file or a safetensors folder),
open one or more conversations, and everything runs on your machine.

**Status:** version 0.4.0 finds and downloads chat models from Hugging
Face, in GGUF or in safetensors (the usual families), keeps a
library of the models on your computer, and holds several conversations
with one of them, kept on your disk and listed in a sidebar, in English
or French (see the [changelog](CHANGELOG.md)). Read the [known
limitations](#known-limitations) before you start.

## Quick start

These steps are written for Arch Linux, where LibrIA is developed. Other
Linux distributions need the same tools under their own package names;
macOS and Windows are untested.

### 1. Prerequisites

```sh
sudo pacman -S --needed rustup just nodejs npm base-devel \
  webkit2gtk-4.1 curl wget file openssl appmenu-gtk-module \
  libappindicator-gtk3 librsvg xdotool
rustup default stable
```

- `rustup` installs Rust; `rust-toolchain.toml` then picks the exact
  version and components the project needs.
- `just` runs the project's recipes; Node.js and npm build the frontend.
- `base-devel` compiles the C code of a few dependencies, such as
  SQLite.
- `webkit2gtk-4.1` and the libraries after it are what Tauri needs to
  open a window (see the [desktop README](apps/desktop/README.md)).

### 2. Build

```sh
git clone https://github.com/CYDER77/libria.git
cd libria
just build
```

The first build takes a few minutes; later builds are faster. It also
downloads llama.cpp's server, `llama-server`, which runs the GGUF models:
the official build pinned in `engines/llama-server.toml`, checked against
its checksum and installed in `engines/installed`. The app is written to
`target/release/libria`. No installer is made yet: run it from there, and
keep the `libria` folder, where the app finds `llama-server`.

### 3. Run

```sh
./target/release/libria
```

The window opens on an invitation to choose a model. The app's log goes
to the terminal it was started from: warnings and errors only, which is
where the reason for an `engine failure` is written. For llama-server's
detailed messages, start it with `RUST_LOG=info ./target/release/libria`.

On Linux, `just install-launcher` adds LibrIA to your desktop's
applications, for your user only; on Wayland, its windows have the app's
icon only then. To remove it:

```sh
rm ~/.local/share/applications/libria.desktop \
  ~/.local/share/icons/hicolor/*/apps/libria.png
```

### 4. Choose a model

LibrIA needs a **chat** (instruct) model, either a **GGUF** file, run
by llama.cpp, or a **safetensors** model, a folder in Hugging Face's
layout, run by candle ([the usual families](#which-models-load)). Base
models, which have no chat template, are refused with a message saying so.

For a first try, this small model is enough on any machine:

- [Qwen2.5-0.5B-Instruct](https://huggingface.co/Qwen/Qwen2.5-0.5B-Instruct-GGUF),
  file `qwen2.5-0.5b-instruct-q4_k_m.gguf` (491 MB, Apache-2.0 licence).

The easiest way is from the app: click **Choose a model…**, which opens
**My models**, then the **Discover** tab, which searches Hugging Face.
Search for `qwen2.5-0.5b-instruct`, open
`Qwen/Qwen2.5-0.5B-Instruct-GGUF`, and click **Download** beside the
`Q4_K_M` file. Discover lists only models that write text, and greys
those LibrIA cannot run, with the reason: an architecture this version
does not know, a file that goes with a model, one too large for this
computer… Each file says whether it fits in your free memory, and how much
of the model it keeps: the more compressed, the smaller, and the worse the
answers. The one marked **Suggested** is the most precise that fits. A large
model split into several files (`…-00001-of-00003.gguf`) is one choice,
downloaded and removed as one.
When Hugging Face does not say enough of a file, or its name says it is
heavily compressed, LibrIA reads its first megabytes once you choose it; and it checks every GGUF file again as its
first bytes arrive, stopping the download, and deleting it, if the file
cannot be used.
Before downloading, LibrIA shows the model's licence: each model has its
own, which LibrIA's does not cover. Once downloaded, click **Use** in
**My models**, and wait for its name to appear in the top bar.
Downloaded files go to `~/.local/share/org.libria.desktop/models/` on
Linux. A download goes on while you chat, can be paused, and survives
closing the app: it waits, paused, in **My models** until you resume
it.

Safetensors models are in Discover too: under the search field, pick
the **Safetensors** (or **All formats**) format, and open
`Qwen/Qwen2.5-0.5B-Instruct`. The repository offers one choice, the
whole model (about 1 GB: weights, configuration and tokenizer),
downloaded as one. Unquantized, a
safetensors model takes about two bytes of memory per weight and writes
more slowly than a `Q4_K_M` GGUF file of the same model. **Use a GGUF
version**, under the files of a safetensors model, leads to its most
downloaded ones.

### Which models load

- **GGUF**: the 153 architectures of chat models the pinned llama.cpp knows,
  the newest among them (Qwen4, Muse Glimmer, Gemma 4, gpt-oss…).
- **Safetensors**, uncompressed, when they fit in memory at two bytes per
  weight (four for Gemma):

  | Family (`model_type`) | Such as | Tried here on |
  |---|---|---|
  | `qwen2` | Qwen2.5, DeepSeek-R1-Distill-Qwen | Qwen2.5-0.5B-Instruct |
  | `qwen3`, `qwen3_moe` | Qwen3, Qwen3-Coder-30B-A3B, DeepSeek-R1-0528-Qwen3-8B | Qwen3-0.6B |
  | `qwen3_5`, `qwen3_5_moe` | Qwen3.5, Qwen3.6, Qwen3.8, Ornith | Qwen3.5-0.8B |
  | `llama` | Llama 3, SmolLM2, TinyLlama, Hermes 3, MiniCPM5 | SmolLM2-135M-Instruct |
  | `mistral`, `ministral3`, `mistral3` | Mistral 7B, Nemo, Small 3, Ministral 3 | Ministral-3-3B-Instruct |
  | `mixtral` | Mixtral 8x7B | — |
  | `phi3` | Phi-3, Phi-3.5, Phi-4 | Phi-4-mini-instruct |
  | `smollm3` | SmolLM3 | SmolLM3-3B |
  | `gemma2`, `gemma3`, `gemma3_text` | Gemma 2, Gemma 3 | — |
  | `granite` | Granite 3 | — |
  | `olmo2`, `olmo3` | OLMo 2, Olmo 3 | — |
  | `muse_glimmer` | Muse Glimmer | — |

  The families without a model tried were compared with Hugging Face's
  transformers on tiny networks, and with the names and sizes of the weights
  of published models, but no real one has chatted yet: it was too large for
  the machine LibrIA is developed on, or not open to all. Of a model that
  also reads images, LibrIA runs the part that writes text. Not in this list:
  Qwen4, Gemma 4, gpt-oss, Nemotron-H, DeepSeek-V3 in safetensors; take
  their GGUF versions.

A model you already have works too: **My models**, **Import a GGUF
file…** (the first one, for a model split into several, the others
beside it) or **Import a safetensors folder…**, then **Use**. To
fetch the GGUF file from the command line:

```sh
mkdir -p ~/models
curl -L -o ~/models/qwen2.5-0.5b-instruct-q4_k_m.gguf \
  https://huggingface.co/Qwen/Qwen2.5-0.5B-Instruct-GGUF/resolve/main/qwen2.5-0.5b-instruct-q4_k_m.gguf
# expected SHA-256: 74a4da8c9fdbcd15bd1f6d01d621410d31c6fc00986f5eb687824e7b93d7a9db
sha256sum ~/models/qwen2.5-0.5b-instruct-q4_k_m.gguf
```

Then write a message: Enter sends, Shift+Enter starts a new line, and
Stop (or Escape) ends a reply early.

Your conversations are saved as you go, in
`~/.local/share/org.libria.desktop/libria.db` on Linux (the [desktop
README](apps/desktop/README.md#where-conversations-and-models-are-kept) gives the
other systems, and how to copy the file). Closing the window while the
model writes keeps the reply so far, marked as stopped before the end.

GGUF models run on the GPU, through Vulkan, when there is one, and on the
processor otherwise. Larger models answer better but need more memory and
are slower. As a rule of thumb, a model needs about as much free RAM as its file
size, plus a little for the conversation. Quantised files named `Q4_K_M`
are a good balance between size and quality.

## Known limitations

Version 0.4.0 is deliberately small. In particular:

- **A full context window ends a conversation.** A model reads a limited
  number of tokens at once, the whole conversation plus its reply: as many
  as it was trained for, or fewer if the memory lacks. **My models** shows
  the number for the model in use. LibrIA warns above the message field once
  a full reply may no longer fit; once it is full, new messages are refused with
  "The conversation is too long for this model". Start a new conversation to
  go on.
- **A long context window takes its memory at once.** A GGUF model takes the
  memory of its whole window as it loads, even for a short conversation: 16
  GiB for Qwen3.8-27B's 262,144 tokens. LibrIA leaves a tenth of the
  computer's memory free (1 GiB at least), but the window cannot be made
  shorter by hand yet. A model without the memory for 16,384 tokens is
  refused.
- **The model is not reloaded at start.** The conversation open last is
  shown again, but a model must be chosen before writing: click **Use**
  beside it in **My models**.
- **Models with restricted access need a Hugging Face account.** Accept
  their terms on their page, then give LibrIA a token of your account in
  **Settings**. The official repositories of Llama and most of Gemma's are
  such ones.
- **An unfinished download is kept for three days.** A download left
  paused (or failed) after a restart waits for you to resume it; once no
  byte was written to it for three days, LibrIA deletes what arrived and
  forgets it at the next start.
- **A crash loses the reply being written.** If LibrIA is killed or
  crashes while the model writes, your message is kept but not the
  reply, and nothing says so; the same happens when the window is closed
  while the model still reads a long conversation, before its first
  word. There is no "ask again" button: send a message again, and the
  model gets both.
- **A full conversation cannot go on.** A reply cut by its length says so
  and continues with a button, but one that fills the context window only
  offers a new conversation.
- **Safetensors models: the usual families only** ([the
  list](#which-models-load)). Discover greys the models of other
  architectures, and they are refused when they load. So are compressed ones (GPTQ, AWQ, bitsandbytes, FP8, MLX…),
  whose GGUF versions it then offers, those their publishers say to be made
  from the same model. Safetensors weights are not quantized: a 7-billion-weight
  model needs about 15 GB of memory, and LibrIA refuses to load a model
  that does not fit in the memory to spare.
- **GGUF models do not run on macOS yet**, and were never tried on
  Windows. Nothing on macOS ends `llama-server` with the app, so LibrIA
  does not start it there rather than leave it behind.
- **A model that fails while it loads leaves none loaded.** LibrIA checks
  a model before it lets go of the one in use, which most refusals leave
  in place. But a failure met later (a file cut in its very last weights,
  for example) comes once the model before is gone: choose it again with
  **Use**.
- **Some graphics drivers crash on a very long context window**, even one
  they said would fit. LibrIA then loads the model again with the shortest
  one, so the load takes longer; the screen may freeze for a moment.
- **Some recent model families are refused.** LibrIA runs one pinned
  build of llama.cpp (`b13368`), which knows 153 architectures of chat
  models. A model of a newer family is greyed in Discover and refused
  when it is imported.
- **Discover's word on a repository comes from one of its files.** The
  Hugging Face hub describes a single GGUF file of each repository, and
  LibrIA takes its word for the others. A model it says nothing of is
  marked "not checked"; another file of the repository may turn out not
  to work, which LibrIA then finds in the first megabytes of its
  download.
- **A model's reasoning counts in the length of the reply.** It is folded
  above the answer and, with most GGUF models, stops at the length chosen
  under the message field (1,024, 2,048 or 4,096 tokens, never more than half
  the longest reply); with gpt-oss and with safetensors models nothing
  stops it early.
- **A long reasoning is slow without a good graphics card.** A model of 30
  billion weights that writes 7 tokens a second takes almost 5 minutes to
  think for 2,048 tokens. LibrIA asks for a low effort unless you choose
  another, with the models that know levels of effort. A model compressed to
  1 bit may then stop without an answer: choose a higher effort.
- **Some safetensors models need twice the memory announced.** The numbers
  of a few, such as DeepSeek-R1-Distill-Qwen-1.5B, outgrow the 16-bit format
  LibrIA converts weights to, which only shows once they are loaded: they are
  loaded again in 32 bits, or refused if the memory lacks. Discover announces
  the 16-bit size.
- **Discover's safetensors search misses the models that also read images**
  (Ministral 3, Gemma 3, Qwen3.5…), unless their publisher files them under
  writing text: it asks the hub for those alone. Download such a model by
  other means, then **Import a safetensors folder…**.
- **Safetensors models run on the CPU only.** `libria-candle` can use a
  GPU (its `cuda` and `metal` features), but the desktop app does not
  enable them yet.
- **Most settings cannot be changed yet.** The temperature, top-k, top-p and
  min-p are those the model's files recommend, or usual values; the longest
  reply is a quarter of the context window (8,192 tokens at most), half for
  a model that thinks (16,384 at most). **My models** shows them for the
  model in use, with where each comes from.

What is planned to lift these limits is listed in [ROADMAP.md](ROADMAP.md).

## Network and privacy

LibrIA runs your models and keeps your conversations on your computer.
It goes online only when you ask it to, and only to Hugging Face:

- **Nothing is sent at start-up.** The models screen opens on **My
  models**; an unfinished download comes back paused. Opening
  **Discover**, searching, opening a repository (the first 64 KiB of one of
  its GGUF files, or its `config.json`, tell the memory a conversation
  takes; for a safetensors model, its GGUF versions are looked for), choosing a file to
  download (its first megabytes may be read to check it), downloading
  or resuming it, and saving or checking your token in **Settings** are
  the only actions that reach the network.
- **What Hugging Face receives**: your search text, the repositories you
  open, the files you download, and the names and versions of LibrIA
  and of the libraries it downloads with, as their user agent. Like any
  web server, it also sees your IP address. Most files come from its
  Xet storage service, also run by Hugging Face.
- **Your token, only if you give one, and only where it is needed.** Some
  models ask you to accept their terms on Hugging Face first. In
  **Settings**, you can give LibrIA a token of your account, read-only, to
  download them. It is kept in your system's keychain and nowhere else, and
  sent only to Hugging Face, when you save it, have it checked, or open or
  download a model with restricted access: Hugging Face then knows it is you.
  Your searches and every other download stay anonymous. LibrIA never uses
  the token of another tool (`HF_TOKEN`, or `~/.cache/huggingface/token`).
- **No telemetry.** LibrIA tells the transfer library (`hf-xet`) not to
  report statistics.
- **The window loads nothing from the internet**: its Content Security
  Policy allows only the app's own files. A model's page opens in your
  browser.

## Layout

The code follows a hexagonal (ports and adapters) architecture:

- `crates/libria-domain`: entities and business rules, no I/O:
  conversations (turn-taking rules, title, creation and update times,
  last model used), messages (a reply's reasoning apart from its answer,
  and why it was cut), generation settings, model descriptors,
  the model catalogue's repositories and files (quantization and parts of
  a split model read from the file names, SHA-256), the models on disk, an estimate of
  whether a model fits in memory, and the compatibility verdict: whether
  a model can be run, with which warnings, or why not, from its facts
  and what the engines can run.
- `crates/libria-application`: use cases (load a model; create, list,
  open, rename and delete a conversation; send a message and stream the
  reply, have a reply that was cut go on, ask again for one that brought
  no answer, choose whether the model thinks; search the model catalogue, list a repository's files, download
  a model file, keep and restore the downloads, import and remove a
  model on disk, reconcile the library with the disk, delete abandoned
  downloads), the generation queue that lets several conversations
  share one model (one reply at a time, first asked first written), the
  download queue (one file at a time, first asked first fetched), the
  engine registry (one inference engine per model format, one model in
  memory at a time), the judgement of a repository's models, and ports
  (traits: inference engine, engine description, conversation repository, clock, id
  generator, reply listener, model catalogue, model downloader, model
  library, list of downloads, system memory, secret store, catalogue
  accounts), depends on the domain
  only. In-memory
  fakes of the ports, and contract test suites that every implementation
  of a port runs, sit behind the `test-support` feature.
- `crates/libria-gguf`: reads what a GGUF file says of its model in its
  header, from its first bytes: pure parsing, no I/O, for a file on disk as
  for one still on the hub. See its [README](crates/libria-gguf/README.md).
- `crates/libria-llama-server`: inference adapter that runs GGUF models
  with llama.cpp's own server, in a process apart, on the GPU or the CPU
  ([ADR 0002](docs/adr/0002-gguf-engine-llama-server.md)). See its
  [README](crates/libria-llama-server/README.md).
- `crates/libria-candle`: inference adapter that runs safetensors models
  (Hugging Face's folders) with candle, on the CPU or, with the `cuda` or
  `metal` feature, on the GPU: a closed list of families. See its
  [README](crates/libria-candle/README.md).
- `crates/libria-store`: storage adapter that keeps conversations, the
  library of model files and the unfinished downloads in a SQLite file,
  with versioned schema migrations. See its [README](crates/libria-store/README.md).
- `crates/libria-hub`: model catalogue adapter that searches the Hugging
  Face hub for GGUF and safetensors models and downloads their files
  into a models folder, resuming an interrupted download and checking
  each file's SHA-256 (or Git blob id for the small files kept in Git).
  See its [README](crates/libria-hub/README.md).
- `crates/libria-keychain`: secret store adapter that keeps the user's
  Hugging Face token in the operating system's keychain (Secret Service on
  Linux, Credential Manager on Windows). See its
  [README](crates/libria-keychain/README.md).
- `apps/desktop`: the Tauri desktop app. One thread owns the
  conversations, the library of models and the downloads (stored by
  `libria-store`), the generation and download queues, and always
  answers; another owns the engine, and a third fetches files. Thin
  Tauri commands pass them requests, and a Svelte chat screen, with its
  list of conversations, and a models screen drive them. See its [README](apps/desktop/README.md).
- `tools/census`: a developers' tool, never shipped, that counts how many
  of the hub's most downloaded models LibrIA can run, with the app's
  verdict; its reports are in `docs/compat`. See its [README](tools/census/README.md).
- `tools/engine`: a developers' tool, never shipped, that installs the
  build of llama.cpp pinned in `engines/llama-server.toml` and reads in
  its sources what it can run. See its [README](tools/engine/README.md).

## Development

In addition to the quick start prerequisites, `just ci` needs
[cargo-deny](https://github.com/EmbarkStudios/cargo-deny)
(`cargo install --locked cargo-deny`). It never downloads `llama-server`
and does not need it: only the recipes that run a model do.

```sh
just              # list the recipes
just dev          # start the desktop app, reloading on save
just build        # build the release app into target/release/libria
just install-launcher  # add that app to the Linux desktop's applications
just ci           # format, clippy, tests, frontend checks and cargo-deny
just fetch-engine # download and verify the pinned llama-server again
                  # (dev and build do it when needed; `cpu`: a variant)
just test-model   # tests with a real model, read from LIBRIA_TEST_MODEL
just test-safetensors  # tests with a real safetensors model folder,
                       # read from LIBRIA_TEST_SAFETENSORS_MODEL
just test-families     # tests with a small real model of each safetensors
                       # family, in LIBRIA_TEST_SAFETENSORS_FAMILIES
just test-thinking     # tests with real models that think, read from
                       # LIBRIA_TEST_THINKING_MODEL (GGUF) and
                       # LIBRIA_TEST_SAFETENSORS_THINKING_MODEL
just test-both-formats  # chats with a GGUF model, then a safetensors
                        # one, in the desktop worker (both variables)
just test-hub     # tests against the real Hugging Face hub (network)
just test-keychain  # tests on the system's own keychain, unlocked
just census       # how many of the hub's most downloaded models LibrIA
                  # can run (network the first time, then compat/cache)
```

`just dev` loads the frontend from Vite's development server, so the
window's Content Security Policy applies only to `just build`. Check a
change that touches the page's resources in the built app.

`just deny` downloads the RustSec advisory database, so it needs network
access.

Releases follow [docs/RELEASING.md](docs/RELEASING.md): a checklist, and
the manual test script to run on the built app.

## Licence

Licensed under either of

- Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE))
- MIT licence ([LICENSE-MIT](LICENSE-MIT))

at your option.

Unless you explicitly state otherwise, any contribution intentionally
submitted for inclusion in the work by you, as defined in the Apache-2.0
licence, shall be dual licensed as above, without any additional terms or
conditions.
