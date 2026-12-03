# LibrIA

LibrIA is an open-source desktop app to chat with large language models
running locally. You pick a model file (GGUF first), open one or more
conversations, and everything runs on your machine.

**Status:** version 0.2.0 loads a GGUF chat model and holds several
conversations with it, kept on your disk and listed in a sidebar, in
English or French, on the CPU (see the [changelog](CHANGELOG.md)). Read
the [known limitations](#known-limitations) before you start.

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

LibrIA needs a **chat** (instruct) model in **GGUF** format. Base models,
which have no chat template, are refused with a message saying so.

For a first try, this small model is enough on any machine:

- [Qwen2.5-0.5B-Instruct](https://huggingface.co/Qwen/Qwen2.5-0.5B-Instruct-GGUF),
  file `qwen2.5-0.5b-instruct-q4_k_m.gguf` (491 MB, Apache-2.0 licence).

The easiest way is from the app: click **Choose a model…**, search for
`qwen2.5-0.5b-instruct` in **Discover**, open
`Qwen/Qwen2.5-0.5B-Instruct-GGUF`, and click **Download** beside the
`Q4_K_M` file. Each file says whether it fits in your free memory.
Before downloading, LibrIA shows the model's licence: each model has its
own, which LibrIA's does not cover. Once downloaded, click **Use** in
**My models**, and wait for its name to appear in the top bar.

A file you already have works too: **My models**, **Import a file…**,
then **Use**. To fetch it from the command line:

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

Version 0.2.0 is deliberately small. In particular:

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
  Hugging Face, are refused: LibrIA cannot use a Hugging Face account
  yet. Download those yourself and import them.
- **Downloads are not resumed by themselves after a restart.** What was
  received is kept for three days: open the file in **Discover** again
  and click **Resume**.
- **A crash loses the reply being written.** If LibrIA is killed or
  crashes while the model writes, your message is kept but not the
  reply, and nothing says so; the same happens when the window is closed
  while the model still reads a long conversation, before its first
  word. There is no "ask again" button: send a message again.
- **A reply cut short by a limit looks complete.** A reply stops at 2048
  tokens, or earlier when the context window is full; it is then shown
  as finished, not as "Stopped before the end".
- **Some recent model families are refused.** LibrIA runs the llama.cpp
  bundled with `llama-cpp-2` 0.1.161, which does not know every model
  architecture. A model of a newer family, such as LFM3, fails to load
  with "The inference engine failed", and the log says
  `unknown model architecture: 'lfm3'`.
- **Some chat templates are not recognised.** The conversation is laid
  out with llama.cpp's built-in template engine. It does not run the
  Jinja template stored in the model file: it recognises 54 known formats
  (ChatML as used by Qwen, Llama 3, Mistral, Gemma 1 to 3, Phi, DeepSeek…)
  by their markers. A model with a newer format, such as Gemma 4, is
  refused when it loads with "The chat template of this model is not
  supported".
- **CPU only.** The inference adapter can use a GPU (`cuda` and `vulkan`
  features of `libria-llama`), but the desktop app does not enable them
  yet.
- **Fixed settings.** Temperature, top_p and the reply length use their
  defaults (0.8, 0.95 and 2048 tokens); they cannot be changed yet.

What is planned to lift these limits is listed in [ROADMAP.md](ROADMAP.md).

## Layout

The code follows a hexagonal (ports and adapters) architecture:

- `crates/libria-domain`: entities and business rules, no I/O:
  conversations (turn-taking rules, title, creation and update times,
  last model used), messages, generation settings, model descriptors,
  the model catalogue's repositories and files (quantization read from
  the file name, SHA-256), the models on disk, and an estimate of
  whether a model fits in memory.
- `crates/libria-application`: use cases (load a model; create, list,
  open, rename and delete a conversation; send a message and stream the
  reply; search the model catalogue, list a repository's files, download
  a model file, import and remove a model on disk, reconcile the library
  with the disk, delete abandoned downloads), the generation queue
  that lets several conversations share one model (one reply at a time,
  first asked first written), and ports (traits: inference engine,
  conversation repository, clock, id generator, reply listener, model
  catalogue, model downloader, model library), depends on the domain
  only. In-memory
  fakes of the ports, and contract test suites that every implementation
  of a port runs, sit behind the `test-support` feature.
- `crates/libria-llama`: inference adapter that runs GGUF models with
  llama.cpp, on the CPU or, with the `cuda` or `vulkan` feature, on the
  GPU. See its [README](crates/libria-llama/README.md).
- `crates/libria-store`: storage adapter that keeps conversations and
  the library of model files in a SQLite file, with versioned schema
  migrations. See its [README](crates/libria-store/README.md).
- `crates/libria-hub`: model catalogue adapter that searches the Hugging
  Face hub for GGUF models and downloads their files into a models
  folder, resuming an interrupted download and checking its SHA-256. The
  desktop app only uses it at start-up so far, to delete downloads
  abandoned for three days. See its
  [README](crates/libria-hub/README.md).
- `apps/desktop`: the Tauri desktop app. One thread owns the conversations
  and the library of models (stored by `libria-store`) and the
  generation queue and always answers; another owns the engine. Thin Tauri commands pass them
  requests, and a Svelte chat screen, with its list of conversations,
  drives them. See its [README](apps/desktop/README.md).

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
just test-model   # tests with a real model, read from LIBRIA_TEST_MODEL
just test-hub     # tests against the real Hugging Face hub (network)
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
