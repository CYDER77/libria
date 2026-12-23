# libria-engine

A developers' tool, never shipped: it installs the build of llama.cpp that
LibrIA runs GGUF models with, and reads in its sources what it can run
([ADR 0002](../../docs/adr/0002-gguf-engine-llama-server.md)).

```sh
just fetch-engine          # this machine's default variant (Vulkan on Linux)
just fetch-engine cpu      # another variant
just build-engine cuda     # from source: cpu, vulkan or cuda
just engine-capabilities   # what the pinned build can run
```

It uses the programs a developer's machine has rather than more crates:
`curl` and `tar` to fetch (`bsdtar` for a Windows archive on Linux), `git`,
`cmake` and a C++ compiler to build, with CUDA's or Vulkan's toolkit.

## Files, in `engines/`

| File | What it is |
|---|---|
| `llama-server.toml` | **The pin**, written by hand: the build, and for each platform and variant the archives, their SHA-256, the files taken from them and their licences |
| `llama-server-capabilities.toml` | Written by `just engine-capabilities`: the architectures and tensor types of that build. Only the sorting of the architectures is done by hand |
| `installed/<platform>/<variant>/` | The engine, with the list of its files (`SHA256SUMS`). Not in Git |
| `installed/<platform>/<variant>.sha256` | The checksum of that list, which the adapter is given. Not in Git |
| `downloads/`, `source/`, `build/` | Kept to go faster next time; may be deleted. Not in Git |

`fetch` checks each archive against the pin before unpacking it, then the
installed files as a whole, and replaces the engine installed before only if
all is as pinned. `build` takes the sources by their commit, which Git
verifies, and leaves OpenSSL and the web page out; its files have a checksum
of their own, which depends on the compiler, so it is not in the pin.

`build cuda` was never run: no machine with the CUDA toolkit was at hand.
The same recipe was run with `cpu` (2 min 9 s on 12 cores).

## Updating llama.cpp

A task of its own, never automatic (ADR 0002).

1. In `engines/llama-server.toml`, change `release`, `build` and `commit`,
   then each archive's `url` and `sha256` (GitHub shows them on the release's
   page).
2. For each engine, run `just fetch-engine <variant> <platform>`. It fails
   and prints the checksum of the new files: put it in `checksum`, and run it
   again. A file missing from an archive is named: see what llama.cpp
   changed.
3. Check the licences against the sources: `vendor/`,
   `ggml/src/ggml-cpu/llamafile` and what the Vulkan backend links.
4. `just engine-capabilities`, then move each name of
   `unsorted_architectures` into `chat_architectures`, or
   `not_chat_architectures` for encoders, embeddings, speech, OCR, decision
   models, drafts and text diffusion. A test fails until the list is empty.
5. `just fetch-engine`, `just ci`, then `just test-model`, also with
   `LIBRIA_TEST_ENGINE=cpu`.
