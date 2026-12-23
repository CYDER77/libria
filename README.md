# LibrIA

LibrIA is an open-source desktop app to chat with large language models
running locally. You pick a model (a GGUF file or a safetensors folder),
open one or more conversations, and everything runs on your machine.

**Status:** version 0.4.0 finds and downloads chat models from Hugging
Face, in GGUF or in safetensors (Qwen2 and Qwen2.5 so far), keeps a
library of the models on your computer, and holds several conversations
with one of them, kept on your disk and listed in a sidebar, in English
or French, on the CPU (see the [changelog](CHANGELOG.md)). Read the [known
limitations](#known-limitations) before you start.

## Quick start

These steps are written for Arch Linux, where LibrIA is developed. Other
Linux distributions need the same tools under their own package names;
macOS and Windows are untested.

### 1. Prerequisites

```sh
sudo pacman -S --needed rustup just nodejs npm base-devel cmake clang \
  webkit2gtk-4.1 curl wget file openssl appmenu-gtk-module \
  libappindicator-gtk3 librsvg xdotool
rustup default stable
```

- `rustup` installs Rust; `rust-toolchain.toml` then picks the exact
  version and components the project needs.
- `just` runs the project's recipes; Node.js and npm build the frontend.
- `base-devel`, `cmake` and `clang` compile llama.cpp, which LibrIA
  builds from source.
- `webkit2gtk-4.1` and the libraries after it are what Tauri needs to
  open a window (see the [desktop README](apps/desktop/README.md)).

### 2. Build

```sh
git clone https://github.com/CYDER77/libria.git
cd libria
just build
```

The first build compiles llama.cpp and takes several minutes; later builds
are faster. The app is written to `target/release/libria`. No installer
is made yet: run it from there, or copy it wherever you like.

### 3. Run

```sh
./target/release/libria
```

The window opens on an invitation to choose a model. The app's log goes
to the terminal it was started from: warnings and errors only, which is
where the reason for an `engine failure` is written. For llama.cpp's
detailed messages, start it with `RUST_LOG=info ./target/release/libria`.

### 4. Choose a model

LibrIA needs a **chat** (instruct) model, either a **GGUF** file, run
by llama.cpp, or a **safetensors** model, a folder in Hugging Face's
layout, run by candle (Qwen2 and Qwen2.5 only so far). Base models,
which have no chat template, are refused with a message saying so.

For a first try, this small model is enough on any machine:

- [Qwen2.5-0.5B-Instruct](https://huggingface.co/Qwen/Qwen2.5-0.5B-Instruct-GGUF),
  file `qwen2.5-0.5b-instruct-q4_k_m.gguf` (491 MB, Apache-2.0 licence).

The easiest way is from the app: click **Choose a model…**, which opens
**My models**, then the **Discover** tab, which searches Hugging Face.
Search for `qwen2.5-0.5b-instruct`, open
`Qwen/Qwen2.5-0.5B-Instruct-GGUF`, and click **Download** beside the
`Q4_K_M` file. Discover lists only models that write text, and marks
those LibrIA cannot chat with: "not supported yet" for an architecture
this version does not run, "not a chat model" for an embedding model, a
voice or a draft for another model. Each file says whether it fits in
your free memory.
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
more slowly than a `Q4_K_M` GGUF file of the same model.

A model you already have works too: **My models**, **Import a GGUF
file…** or **Import a safetensors folder…**, then **Use**. To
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

Larger models answer better but need more memory and are slower on the
CPU. As a rule of thumb, a model needs about as much free RAM as its file
size, plus a little for the conversation. Quantised files named `Q4_K_M`
are a good balance between size and quality.

## Known limitations

Version 0.4.0 is deliberately small. In particular:

- **A full context window ends a conversation.** The model reads at
  most 4096 tokens (the whole conversation plus its reply). Once the
  conversation reaches that size, every new message is refused with "The
  conversation is too long for this model". Start a new conversation to
  go on.
- **The model is not reloaded at start.** The conversation open last is
  shown again, but a model must be chosen before writing: click **Use**
  beside it in **My models**.
- **Some models cannot be downloaded from the app.** Models published
  in several files (`…-00001-of-00003.gguf`) are not listed, and
  repositories with restricted access, whose terms must be accepted on
  Hugging Face, are refused: LibrIA uses no Hugging Face account, not
  even one you logged in to with other tools. Download those yourself
  and import them.
- **An unfinished download is kept for three days.** A download left
  paused (or failed) after a restart waits for you to resume it; once no
  byte was written to it for three days, LibrIA deletes what arrived and
  forgets it at the next start.
- **A crash loses the reply being written.** If LibrIA is killed or
  crashes while the model writes, your message is kept but not the
  reply, and nothing says so; the same happens when the window is closed
  while the model still reads a long conversation, before its first
  word. There is no "ask again" button: send a message again.
- **A reply cut short by a limit looks complete.** A reply stops at 2048
  tokens, or earlier when the context window is full; it is then shown
  as finished, not as "Stopped before the end".
- **Safetensors models: Qwen2 and Qwen2.5 only.** Discover marks the
  other architectures as "not supported yet", and they are refused when
  they load. Safetensors weights are not quantized: a 7-billion-weight
  model needs about 15 GB of memory, and LibrIA refuses to load a model
  that does not fit in the memory to spare.
- **A refused model leaves none loaded.** When a model is refused as it
  loads (a damaged file, a folder that lacks a file, too little memory…),
  the model in use before is unloaded too: choose it again with **Use**.
- **Some recent model families are refused.** LibrIA runs the llama.cpp
  bundled with `llama-cpp-2` 0.1.161, which does not know every model
  architecture. A model of a newer family, such as LFM3, is marked "not
  supported yet" in Discover; imported, it fails to load with "The
  inference engine failed", and the log says
  `unknown model architecture: 'lfm3'`. Discover reads the architecture
  the Hugging Face hub gives for the repository: when the hub names
  none, nothing is marked.
- **Some chat templates of GGUF models are not recognised.** The
  conversation is laid out with llama.cpp's built-in template engine. It does not run the
  Jinja template stored in the model file: it recognises 54 known formats
  (ChatML as used by Qwen, Llama 3, Mistral, Gemma 1 to 3, Phi, DeepSeek…)
  by their markers. A model with a newer format, such as Gemma 4, is
  refused when it loads with "The chat template of this model is not
  supported".
- **CPU only.** The inference adapters can use a GPU (the `cuda` and
  `vulkan` features of `libria-llama`, `cuda` and `metal` of
  `libria-candle`), but the desktop app does not enable them yet.
- **Fixed settings.** Temperature, top_p and the reply length use their
  defaults (0.8, 0.95 and 2048 tokens); they cannot be changed yet.

What is planned to lift these limits is listed in [ROADMAP.md](ROADMAP.md).

## Network and privacy

LibrIA runs your models and keeps your conversations on your computer.
It goes online only when you ask it to, and only to Hugging Face:

- **Nothing is sent at start-up.** The models screen opens on **My
  models**; an unfinished download comes back paused. Opening
  **Discover**, searching, opening a repository, and downloading or
  resuming a file are the only actions that reach the network.
- **What Hugging Face receives**: your search text, the repositories you
  open, the files you download, and the names and versions of LibrIA
  and of the libraries it downloads with, as their user agent. Like any
  web server, it also sees your IP address. Most files come from its
  Xet storage service, also run by Hugging Face.
- **No account, no telemetry.** LibrIA sends no token, even when you
  logged in to Hugging Face with other tools (`HF_TOKEN`, or
  `~/.cache/huggingface/token`), and tells the transfer library
  (`hf-xet`) not to report statistics.
- **The window loads nothing from the internet**: its Content Security
  Policy allows only the app's own files. A model's page opens in your
  browser.

## Layout

The code follows a hexagonal (ports and adapters) architecture:

- `crates/libria-domain`: entities and business rules, no I/O:
  conversations (turn-taking rules, title, creation and update times,
  last model used), messages, generation settings, model descriptors,
  the model catalogue's repositories and files (quantization read from
  the file name, SHA-256), the models on disk, an estimate of
  whether a model fits in memory, and the compatibility verdict: whether
  a model can be run, with which warnings, or why not, from its facts
  and what the engines can run.
- `crates/libria-application`: use cases (load a model; create, list,
  open, rename and delete a conversation; send a message and stream the
  reply; search the model catalogue, list a repository's files, download
  a model file, keep and restore the downloads, import and remove a
  model on disk, reconcile the library with the disk, delete abandoned
  downloads), the generation queue that lets several conversations
  share one model (one reply at a time, first asked first written), the
  download queue (one file at a time, first asked first fetched), the
  engine registry (one inference engine per model format, one model in
  memory at a time), the judgement of a repository's models, and ports
  (traits: inference engine, engine description, conversation repository, clock, id
  generator, reply listener, model catalogue, model downloader, model
  library, list of downloads, system memory), depends on the domain
  only. In-memory
  fakes of the ports, and contract test suites that every implementation
  of a port runs, sit behind the `test-support` feature.
- `crates/libria-llama`: inference adapter that runs GGUF models with
  llama.cpp, on the CPU or, with the `cuda` or `vulkan` feature, on the
  GPU. See its [README](crates/libria-llama/README.md).
- `crates/libria-llama-server`: the adapter meant to replace it, which
  runs GGUF models with llama.cpp's own server, in a process apart
  ([ADR 0002](docs/adr/0002-gguf-engine-llama-server.md)). The app does
  not use it yet. See its [README](crates/libria-llama-server/README.md).
- `crates/libria-candle`: inference adapter that runs safetensors models
  (Hugging Face's folders) with candle, on the CPU or, with the `cuda` or
  `metal` feature, on the GPU. Qwen2 and Qwen2.5 only so far. See its
  [README](crates/libria-candle/README.md).
- `crates/libria-store`: storage adapter that keeps conversations, the
  library of model files and the unfinished downloads in a SQLite file,
  with versioned schema migrations. See its [README](crates/libria-store/README.md).
- `crates/libria-hub`: model catalogue adapter that searches the Hugging
  Face hub for GGUF and safetensors models and downloads their files
  into a models folder, resuming an interrupted download and checking
  each file's SHA-256 (or Git blob id for the small files kept in Git).
  See its [README](crates/libria-hub/README.md).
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
(`cargo install --locked cargo-deny`). GPU builds of the inference
adapter need more packages: see the
[libria-llama README](crates/libria-llama/README.md).

```sh
just              # list the recipes
just dev          # start the desktop app, reloading on save
just build        # build the release app into target/release/libria
just ci           # format, clippy, tests, frontend checks and cargo-deny
just fetch-engine # download and verify the pinned llama-server (once)
just test-model   # tests with a real model, read from LIBRIA_TEST_MODEL
                  # (needs the engine fetched)
just test-safetensors  # tests with a real safetensors model folder,
                       # read from LIBRIA_TEST_SAFETENSORS_MODEL
just test-both-formats  # chats with a GGUF model, then a safetensors
                        # one, in the desktop worker (both variables)
just test-hub     # tests against the real Hugging Face hub (network)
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
