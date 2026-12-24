# ADR 0002: The engine for GGUF models: llama-server

- **Status:** accepted by the maintainer, 2026-12-23 (proposed
  2026-12-17). The maintainer chose llama-server before the spike; the
  spike found out how to use it, and what it costs.
- **Evidence:** branch `spike/llama-server`, folder `spikes/` (a throwaway
  program, never merged; its README says how to run it again).

## Context

LibrIA runs GGUF models in its own process through `llama-cpp-2`
(`libria-llama`), which compiles the llama.cpp its release bundles. The
census that opened milestone 4 bis
([census-2026-12-17](../compat/census-2026-12-17.md)) found 120 of the 200
most downloaded GGUF repositories usable (16 without warnings) and 68
unusable. Most of the reasons come from the engine, not from the models:

- **Architectures arrive late.** `llama-cpp-2` 0.1.161 bundles a llama.cpp
  that knows 155 architectures; llama.cpp knows 189 on 2026-12-16. Twelve
  of the 200 repositories are refused for an architecture the newer one
  knows (`inkling2_loop`, `deepseek41`, `k2-horizon`, `lfm3`).
- **Chat templates.** The built-in template engine knows a fixed list of
  formats: 18 repositories are refused for their template (15 Gemma 4, 3
  Spark 2.5), and a template it does recognise can be laid out wrongly
  (the 1-bit Qwen3.8-27B answered nothing under ChatML, ROADMAP diagnosis
  point 5).
- **What a chat engine needs beyond the model:** reasoning told apart from
  the answer, a cache of the conversation between replies (the whole
  conversation is read again before each reply: 4.4 s for 3,000 tokens of
  the smallest model), the GPU, split models. Each is a ROADMAP item that
  LibrIA would write and keep itself.

The options weighed for milestone 4 bis, as the ROADMAP and the census
lay them out (the maintainer's own list may differ):

1. **Keep `llama-cpp-2`** and write what is missing: Jinja templates with
   minijinja, the reasoning split, a context cache per conversation, the
   GPU features, and wait for a `llama-cpp-2` release to bring each new
   architecture.
2. **`llama-cpp-2` at a git revision, or llama.cpp's bindings kept by
   LibrIA**, to choose the llama.cpp version. Architectures come sooner;
   the rest of option 1 remains; a git source breaks `deny.toml`'s rules.
3. **llama-server**, llama.cpp's own HTTP server, in a process of its own,
   shipped in the installer. Chosen.
4. **An engine process of LibrIA's own** on llama.cpp's C API: the same
   isolation, a protocol LibrIA owns, and llama.cpp built by LibrIA for
   every platform and GPU. This is what Jan does (below).
5. **An engine the user installs** (Ollama, LM Studio): set aside, since
   the app must work alone and those keep their own model stores.

The engine must fit what is already decided: the `InferenceEngine` port
is synchronous and the desktop runs the engine on a thread of its own;
nothing goes online unless the user asks; an adapter hides its
technology; errors reach the user as `ErrorCode`s.

Everything below was measured on the maintainer's laptop: AMD Ryzen AI 9
HX 370 (12 cores), 62 GB of memory, Radeon 890M integrated GPU (Mesa
RADV, 32 GB of shared memory visible to Vulkan), no usable NVIDIA GPU,
Arch Linux (kernel 7.3.8). The desktop with the RTX 4080 SUPER could not be
reached from the session: **CUDA was not run** (see "CUDA").

## Findings

### The engine builds

llama.cpp publishes a build several times a day, as GitHub prereleases
named by number (`b13406` to `b13435` on 2026-12-17 alone). A versioned
release names one of them: **v1.2.0 is build `b13368`** (commit
`7b923e60a`, 2026-12-16), the build used here. Each build has 37 archives,
with SHA-256 digests and GitHub build attestations.

| Archive (x64) | Size | What it holds |
|---------------|-----:|---------------|
| Ubuntu, CPU | 24.5 MB | every tool, 14 CPU backends (one per instruction set, from SSE4.2 to Zen 4), chosen at run time |
| Ubuntu, Vulkan | 29.0 MB | the same files, plus `libggml-vulkan.so` (13.5 MB) |
| Ubuntu, CUDA 12.8 / 13.5 | 243 / 228 MB | a separate build: CPU backends plus `libggml-cuda.so` (235 MB) |
| CUDA runtime for it (`cudart-…`) | 594 / 444 MB | `libcublasLt` (552 MB), `libcublas` (57 MB), `libcudart` (0.8 MB) |
| Ubuntu, ROCm 10.0 | 448 MB | for AMD discrete GPUs (not tried) |
| Windows, CPU / Vulkan | 27 / 31 MB | the same layout as DLLs, plus `libomp.dll` |
| Windows, CUDA 12.4 / 13.5 | 390 / 230 MB | plus a runtime archive, as on Linux |
| macOS arm64 (Metal) | 17.6 MB | not examined |

- **The Linux CPU and Vulkan archives run on Arch as they are.** They
  were built on Ubuntu 22.04 with GCC 11.4 and need glibc 2.34 or later,
  libstdc++, libgomp, zlib, brotli, zstd and **OpenSSL 3** (`libssl.so.3`);
  the Vulkan backend needs `libvulkan.so.1` and a Vulkan driver. Every
  binary finds its libraries beside it (`RUNPATH $ORIGIN`), so the folder
  runs from anywhere, also from a path with a space. One catch: Arch's
  `openssl` is now 4.1; `libssl.so.3` comes from the `openssl-3`
  compatibility package, installed here only because Python needs it.
  llama-server uses OpenSSL only to download models, which LibrIA never
  asks of it.
- **GPU backends are optional plugins.** The Vulkan build with no Vulkan
  driver visible lists no device and runs on the CPU; the CUDA build,
  without the CUDA runtime on this machine, started (0.32 s) and answered
  on the CPU.
- **CUDA: an official Linux archive exists**, so building from source was
  not needed. `libggml-cuda.so` targets, among others, `sm_89` (the RTX
  4080 SUPER). It is a separate build: its `libggml-base.so` differs from
  the Vulkan archive's, so its CUDA backend cannot simply be dropped into
  the Vulkan folder. `spikes/llama-server/run-cuda.sh` runs the spike with
  it on the desktop.
- **Windows** (inspected, not run): the DLLs need the Visual C++ runtime
  (`VCRUNTIME140.dll`, `VCRUNTIME140_1.dll`, `MSVCP140.dll`), which the
  zip does not hold, and `vulkan-1.dll`, which GPU drivers install.
- **What llama-server alone needs** (Linux, CPU and Vulkan): 33 files,
  60 MB, 23 MB compressed; 40 MB with only the generic CPU backend.

### Starting, readiness, stopping

The spike starts `llama-server -m <file> --host 127.0.0.1 --port <port>
--no-webui` with the key in `LLAMA_API_KEY`, through `std::process`, and
talks to it with `ureq` (blocking, no TLS).

- **The key** is not on the command line (`/proc/<pid>/cmdline` checked);
  the log shows only its last four characters, and only at trace level.
  `GET /health` is public; `/v1/models`, `/props`, `/slots` and the chat
  answer 401 without the key or with a wrong one, as an OpenAI-style JSON
  error.
- **The port:** the spike asks the system for a free port, releases it
  and passes it on, which leaves a short race. `--port 0` also works: the
  server takes a port from the system and logs `listening on
  http://127.0.0.1:<port>`, at the end of loading, so the app would read it
  from the log.
- **Readiness:** the socket opens within 20 to 270 ms, `/health` answers
  503 ("Loading model") while the model loads and 200 once it is ready. A
  load that fails ends the process (below).
- **A clean stop:** SIGTERM, exit status 0 in 130 to 150 ms (up to 0.5 s
  for an 8 GB model). SIGKILL was never needed.

Time to ready and memory, Qwen2.5-0.5B-Instruct Q4_K_M, median of three:

| | Ready | Resident memory |
|---|---:|---:|
| `llama-cpp-2` in LibrIA's process (ADR 0001, 4,096-token context) | 0.14 s (load) | 546 MiB |
| llama-server, CPU, `-c 4096 -np 1` | 0.27 s | 633 MiB (469 file, 150 anonymous) |
| llama-server, CPU, defaults (32,768 tokens, 4 slots) | 0.31 s | 969 MiB |
| llama-server, Vulkan, `-c 4096 -np 1` | 0.79 s | 222 MiB, the rest in GPU memory |

The extra process costs about 0.13 s and 90 MiB on the CPU, and 40
threads (12 computing, the rest serving HTTP). Larger models were ready in
1.1 s (Gemma 4 E2B, CPU) to 8.8 s (Qwen3.8-27B, Vulkan, the file not yet
in the page cache). Generation was as fast as in-process or faster (133
to 152 tokens/s for the 0.5B model on short replies, 119 in ADR 0001), the
newer llama.cpp included. The integrated GPU helps large models only:
Qwen3.8-27B writes 10.7 tokens/s on Vulkan and 5.8 on the CPU, while the
0.5B model reads a short prompt slower on Vulkan (178 tokens/s) than on
the CPU (800 to 1,060).

### When the app dies

- **Linux, a plain child:** LibrIA's stand-in, killed with SIGKILL, left
  the server running, adopted by systemd's user instance, answering
  `/health` and holding its memory.
- **With `PR_SET_PDEATHSIG`** (SIGKILL), set between fork and exec, the
  server died with its parent. The signal follows the *thread* that
  started the child, not the process: started from a thread that then
  ended, the server was killed 20 ms after it started. The engine thread,
  which lives as long as the app, must start it.
- **Windows** (not tested): the usual way is a Job Object with
  `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`, given the child; when LibrIA's
  process ends, however it ends, Windows kills the server. Stopping it
  cleanly there means `TerminateProcess` or a console control event, since
  there is no SIGTERM.
- **macOS:** no equivalent of `PR_SET_PDEATHSIG`; not examined.

### Streaming `/v1/chat/completions`

- Server-sent events, one token per event: `data: {…}` lines of
  `chat.completion.chunk` objects (`id`, `created`, `model`,
  `system_fingerprint` `b13368-7b923e60a`, `choices[0].delta`). The first
  carries `{"role": "assistant", "content": null}` and comes with the
  first token, not before the prompt is read. The last has an empty delta,
  the `finish_reason` and a `timings` object (tokens read from the cache
  and evaluated, tokens written, speeds); then `data: [DONE]`. `usage`
  only when asked for.
- `finish_reason` is `stop` at the end of the turn and `length` at
  `max_tokens`, which counts reasoning tokens too.
- **Reasoning:** with the default `--reasoning-format` (auto), the
  reasoning comes in `delta.reasoning_content` and the answer in
  `delta.content`, for Qwen3.8 (`<think>`), Gemma 4, gpt-oss (its
  channels) and Inkling 2. With `"reasoning_format": "none"` in the
  request, `<think>` stays in `content`.
- **`chat_template_kwargs: {"enable_thinking": false}`**: Qwen3.8 and
  Gemma 4 then answer without reasoning; gpt-oss and Inkling 2 ignore it.
  `"reasoning_effort": "none"` brings gpt-oss down to one line of
  reasoning; Inkling 2 reasons whatever it is told. `GET /props` gives each
  template's abilities (`chat_template_caps`: reasoning effort and its
  levels, preserved reasoning, tools).

### Stopping a reply

- **Closing the stream stops the generation at once:** the server logs
  "cancel task" and the slot was idle 21 to 24 ms after the close (0.5B
  model) and 187 ms after it (Qwen3.8-27B at 93 ms a token): one or two
  tokens. The next request was served at once.
- **`POST /v1/chat/completions/control`** with `{"id": …, "action":
  "reasoning_end"}` needs `"reasoning_control": true` in the chat request
  (otherwise: `{"success": false, "message": "reasoning control not
  enabled for this completion"}`). On Qwen3.8 it answered `{"success":
  true}` in 90 ms, one more reasoning token came, and the answer began
  0.46 s later. **On gpt-oss it broke the reply:** `{"success": true}`,
  then the stream ended with no `finish_reason` and no `[DONE]`, while
  the model went on writing some 450 tokens that nobody saw; the server's log
  says its output parser failed ("unparsed peg-native output").

### Memory: what `--fit` chooses

- **The context is the model's training context**, shared by four slots
  (`-np` auto) in one cache: 32,768 tokens for Qwen2.5-0.5B, 131,072 for
  gpt-oss, 262,144 for Qwen3.8-27B and the Gemma 4 merge, 1,048,576 for
  Inkling 2.
  `--fit` (on by default) lowers the context, then the GPU layers, only
  when its projection exceeds the free GPU memory minus 1 GiB; on a
  CPU-only build it compares with the machine's *total* memory.
- **What that costs on this machine:**

  | Model (file size) | Build, context | Memory taken |
  |---|---|---|
  | Inkling-2-Mini `UD-IQ1_S` (7.8 GB) | CPU, 1,048,576 | 41 GB resident (33.7 GB anonymous) |
  | Qwen3.8-27B `UD-IQ1_S` (6.2 GB) | CPU, 262,144 | 23 GB |
  | Qwen3.8-27B `UD-IQ1_S` | Vulkan, 262,144 | 24 GB of shared GPU memory |
  | Phi-3.5-mini `Q4_K_M` (2.4 GB) | Vulkan, 75,520 (lowered by `--fit`) | 30.9 GB; the system's available memory fell from 48.4 to 21.1 GB |
  | Phi-3.5-mini `Q4_K_M` | Vulkan, `-c 8192` | 5.9 GB |
  | Inkling-2-Mini (both files) | Vulkan, `--fit`'s choice | **crash**: "Not enough memory for command submission", `vk::DeviceLostError`, SIGABRT and a core dump |
  | Inkling-2-Mini `UD-IQ1_S` | Vulkan, `-c 8192` | loads, 21 tokens/s |

  The integrated GPU's memory is the system's, so on this machine `--fit`
  takes up to half of it for one model's context.
- **Where it is reported:** the context in `GET /props`
  (`default_generation_settings.n_ctx`) and `GET /slots` (each slot's
  `n_ctx`); the GPU layers and the memory per device only in the log, at
  `-lv 4` (`offloaded 25/25 layers to GPU`, `projected to use 825 MiB of
  device memory`). `llama-fit-params -m <file>`, shipped in the archive,
  prints what `--fit` would choose (`-c 74496 -ngl -1` for Phi-3.5) in
  0.24 s, without loading the weights.

### Prompt cache

A conversation of 3,350 tokens, then one question per turn
(`--cache-prompt` and `--cache-ram`, on by default, one slot):

| Turn | Qwen2.5-0.5B, CPU: tokens read, first token | Qwen3.8-27B, Vulkan, thinking off |
|---|---|---|
| A1, the whole conversation | 3,350 tokens, 3.55 s | 3,366 tokens, 21.3 s |
| A2, the next turn | 16 tokens, 0.06 s | 20 tokens, 0.50 s |
| A3 | 15 tokens, 0.06 s | 19 tokens, 0.50 s |
| B1, another conversation | 3,335 tokens, 3.60 s | 3,355 tokens, 21.4 s |
| A4, back to A | 18 tokens, 0.07 s | 22 tokens, 0.57 s |

The server keeps idle conversations in memory (`--cache-ram`, at most
8 GiB by default) and takes one up again where it stopped: the 27B
server's resident memory grew from about 0.3 GB to 3.5 GB, holding the
conversation set aside. The
ROADMAP item "Keep one llama.cpp context per conversation" is answered
by the server.

### The models of `models-dev/`, and others

| File | Loads | Its own template, and the answer |
|---|---|---|
| Qwen3.8-27B `UD-IQ1_S` | yes, 2 to 9 s | yes (Jinja, 9,993 characters). On Vulkan it reasoned (2,645 characters) and answered in French; once on CPU it reasoned 7,418 characters and stopped without an answer (a 1-bit file). Thinking off: a direct answer both times. 10.7 tokens/s Vulkan, 5.8 CPU |
| Inkling-2-Mini `UD-IQ1_S`, `UD-IQ1_M` | yes on CPU (7.4 s); on Vulkan only with `-c 8192` (tried on `UD-IQ1_S`) | yes: answers in French, always after a short reasoning. 14.5 tokens/s CPU, 21 Vulkan |
| `model.safetensors` (the Qwen2.5-0.5B folder) | no: exit status 1 in 0.22 s, "invalid magic characters … expected 'GGUF'" | |
| Gemma 4: `gemma-4-E2B-it-Q4_K_M` (downloaded for the spike) | yes, 1.1 s CPU, 2.0 s Vulkan | yes (18,809 characters): reasoning apart, thinking off obeyed. 37.5 tokens/s CPU, 44 Vulkan |
| Gemma 4: `gemma4-coding-Q2_K` (a community merge, outside `models-dev/`) | yes | template accepted, answers gibberish on both builds: the file |
| A split model (the 0.5B cut in 4 parts), given its first part | yes, 1.0 s | yes |
| The same with a part missing | no: exit status 1, the log names the missing part | |
| gpt-oss-20b `MXFP4` | yes, 5.4 s | yes, reasoning apart; 26 tokens/s Vulkan |
| gpt-oss-20b's eagle3 draft head (a companion file) | no: **SIGSEGV** and a core dump, no error message | |
| LFM3-Omni-2B `BF16` (`lfm3`, unknown to `libria-llama`) | yes | yes |
| Phi-3.5-mini `Q4_K_M` | yes | yes |

A refused file ends the server with exit status 1 and its reason in
`E`-level log lines; a crash ends it by a signal. On a crash, llama.cpp
starts `gdb` to print a backtrace into the log, unless `GGML_NO_BACKTRACE`
is set.

### The sampling a GGUF file recommends

**Applied.** When the command line leaves a setting unset, llama.cpp
takes it from the file's `general.sampling.*` (`common/common.cpp`), shows
it in `/props` and uses it for every request that leaves it unset (`/slots`
after a request): Qwen3.8 temperature 1.0, top_k 20, top_p 0.95; Gemma 4
top_k 64; Inkling 2 temperature 1.0, top_k 0, top_p 1.0, min_p 0;
LFM3-Omni temperature 0, top_k 1. Files without them get llama.cpp's
defaults (temperature 0.8, top_k 40, top_p 0.95, min_p 0.05). A value in
the request wins.

### Network

The server, a chat and the stop ran in a network namespace with only the
loopback interface: it needs no network. That it never *tries* was not
proven (no `strace` on the machine). Only options LibrIA would not pass
go online (`-hf`, `--model-url`, tools, MCP); `--offline` forbids it.

### Jan, for comparison

Jan (janhq/jan, `main` on 2026-12-17) does not ship llama-server: it
builds an engine process of its own, `jan-llama-worker`, from a llama.cpp
revision pinned in a `build.rs`, with every CPU backend and Vulkan in
every variant (plus CUDA 12, CUDA 13 or ROCm variants), and ships it with
the ggml libraries as Tauri resources (`resources/bin/jan-llama-worker`,
`resources/bin/lib*.so*`). Its history shows an engine update every one to
two weeks (b11669 on 2026-10-23, b12110 on 2026-11-05, b12359 on
2026-11-16).

### What the census could gain

An estimate, not a census run: of the top 200 GGUF repositories, the 12
refused for an architecture b13368 knows and the 18 refused for their
template (Gemma 4's now accepted) could become usable: from 120 to up to
150. `strata-ple` (4 repositories) is still unknown upstream. The census
should be run again with a description of the new engine to confirm.

## Decision

**Run GGUF models through llama-server**, llama.cpp's own server, in a
process the app starts and stops, reached over HTTP on 127.0.0.1 with a
random key per start, shipped inside the installer and never downloaded.
From the spike:

- start it with `--host 127.0.0.1 --port <port> --no-webui --offline`,
  the key in `LLAMA_API_KEY`, `GGML_NO_BACKTRACE` set, and **always a
  context size and one slot chosen by LibrIA** (`-c`, `-np 1`), with a
  bounded `--cache-ram`: never `--fit`'s choice of context (**amended by
  task 4b.8**: `--fit` chooses, within the margin LibrIA gives it, see the
  end);
- tie the server's life to the app: `PR_SET_PDEATHSIG` from the engine
  thread on Linux, a Job Object on Windows, SIGTERM (or its Windows
  equivalent) on exit;
- keep LibrIA's own checks before a load (companion files, split parts,
  the header), since the server crashes on some files and explains a
  refusal only in its log;
- stream with `reasoning_content` apart, stop a reply by closing the
  stream, and leave `reasoning_end` aside until it works for every
  reasoning format (used since task 4b.7 for the formats where it works,
  see the end).

This is a structural decision, meant to last. Shipping llama.cpp's own
archives is the way to start, not necessarily the way to stay (below).

### Pinning and updating the engine

- **One pinned build for every platform**, named by its build number and
  commit, written once in the repository (for example
  `engine/llama-cpp.toml`) with the SHA-256 of each archive used. A `just`
  recipe fetches the archives, checks the digests (and the GitHub build
  attestation) and unpacks them into a folder Git ignores; development,
  tests and installers all use that folder. Today's pin: v1.2.0, `b13368`.
- **Prefer a build a versioned release names**; take a nightly build only
  for a fix LibrIA needs.
- **Update on purpose, never automatically:** at the start of a
  milestone, for an architecture or a fix LibrIA needs, and at once for a
  security advisory (then a LibrIA patch release). An update is a task of
  its own: read the release notes' "API changes" for the server, move the
  pin and the digests, regenerate the list of architectures from the
  tag's `src/llama-arch.cpp`, run the engine's contract suite against the
  real server on CPU and Vulkan (`just test-model`), run the census again
  offline and the watch list, run `run-cuda.sh` on the NVIDIA desktop, and
  record what changed.
- **The user cannot swap the engine** for now; one LibrIA release ships
  one llama.cpp build.

### Bundling the engine in the installers

- **As a resource folder, not a sidecar:** Tauri's `bundle.resources`
  copies the engine folder (`llama-server`, its libraries, the ggml
  backends) into the app, which starts it from
  `<resource dir>/engine/llama-server`. `externalBin` would copy the
  executable alone beside the app's (in `/usr/bin` for a `.deb`), away from
  the libraries its `RUNPATH` expects. Jan does the same. Still to check:
  that the bundler keeps the executable bit, on AppImage and `.deb`.
- **Linux (AppImage, `.deb`):** CPU and Vulkan in every package: 60 MB,
  23 MB compressed. The `.deb` declares glibc, libstdc++, libgomp, zlib,
  brotli, zstd, OpenSSL 3 and the Vulkan loader; the AppImage carries what
  it cannot rely on. Building llama-server ourselves at the pinned tag
  (`-DLLAMA_OPENSSL=OFF`, `GGML_BACKEND_DL`, `GGML_CPU_ALL_VARIANTS`,
  Vulkan) would remove the OpenSSL 3 dependency and choose the glibc
  baseline; it needs a CI job per platform.
- **Windows (NSIS):** the CPU and Vulkan zip's files, plus the Visual C++
  runtime DLLs, copied beside them (Microsoft allows it for those files)
  or installed by the redistributable.
- **NVIDIA:** CUDA adds about 845 MB unpacked (`libggml-cuda.so` and the
  CUDA libraries), so it cannot go into every installer: a separate
  "NVIDIA" variant whose engine is the official CUDA build (which falls
  back to the CPU without the GPU, as measured), or a combined CPU, Vulkan
  and CUDA build of our own, as Jan does. To decide once CUDA has run on
  the desktop.
- **macOS:** the Metal archive; every binary must be signed and
  notarized. Not examined.
- **Licences:** llama.cpp is MIT; it carries cpp-httplib and nlohmann/json
  (MIT), Wuffs and shaderc (Apache-2.0), miniaudio (MIT-0 or public
  domain), subprocess.h and hashing code (public domain or MIT); Windows
  adds libomp (Apache-2.0 with the LLVM exception); the CUDA libraries are
  under NVIDIA's licence, which allows shipping them. The archives hold
  only llama.cpp's own licence, and `cargo deny` sees none of this: the
  installer must gather the notices from the tag's sources, checked at
  each update.

## Consequences

- `libria-llama` and `llama-cpp-2` give way to an adapter that starts,
  watches and stops the server and speaks HTTP and server-sent events to
  it, behind the same synchronous `InferenceEngine` port; the engine
  thread owns the process. It needs a blocking HTTP client: `ureq` (the
  spike's: 15 crates with `serde_json` and `libc`, `cargo deny` clean) or `reqwest`'s
  blocking API, already in the graph through `libria-hub` but running a
  tokio runtime of its own.
- LibrIA no longer compiles llama.cpp: no cmake, clang or bindgen in its
  build, and the `unsafe` block of `description.rs` goes with
  `llama-cpp-sys-2`. One `unsafe` block comes in (`pre_exec` and `prctl`
  on Linux), and Windows code for the Job Object.
- `EngineDescription` changes: the architectures must come from the
  pinned tag's sources (a generated list, kept in step by a test), and a
  chat template can only be judged by a running server (`/apply-template`
  needs a loaded model). Judging templates before a download needs
  another way: minijinja as a stand-in, or "not judged".
- Errors: the adapter maps an exit status, a signal or the log's `E`
  lines to `ErrorCode`s; matching log text is fragile and must be checked
  at each update. The server's log goes to `tracing`.
- Memory becomes LibrIA's explicit choice: the context size (a setting,
  bounded by the memory fit, which `llama-fit-params` can inform), one
  slot, the RAM cache's size.
- ROADMAP items change nature: the Jinja template, the context cache, the
  GPU, split models and newer architectures come with the server;
  reasoning still needs the domain, the store and the screen, the adapter
  only reading `reasoning_content`.
- Tests: the engine's contract suite runs against the real server, which
  `just` fetches; CI needs it.

## What argues against it, plainly

- **Its defaults do not suit a desktop app.** Left to itself, the server
  takes the model's whole training context: 23 to 41 GB of memory on the
  CPU, up to 31 GB of the integrated GPU's shared memory, and a GPU crash
  for Inkling 2. LibrIA has to own the memory policy anyway; the server
  does not take that off its hands.
- **Its errors are text, or crashes.** Exit status 1 for every refusal,
  the reason only in the log; a segmentation fault and a core dump for a
  companion file. Telling the user why still needs LibrIA's own checks and
  log matching, which is no stable interface.
- **A fast-moving API with no promise of stability.** Builds come daily,
  options are renamed or removed between releases, the README makes "no
  strong claims of compatibility with OpenAI API spec", and this one build
  already showed a bug (`reasoning_end` on gpt-oss). Every update means
  testing again.
- **Size and variants.** CPU and Vulkan are small, but NVIDIA support adds
  some 845 MB unpacked: "never downloaded at first run" means a separate
  NVIDIA installer or a very large one. ROCm would be the same.
- **Release engineering moves to LibrIA.** The official Linux build needs
  OpenSSL 3 (already a compatibility package on Arch) and glibc 2.34, the
  Windows build needs the Visual C++ runtime; a robust bundle means
  building llama.cpp ourselves for each platform, which `llama-cpp-2` did
  at compile time.
- **Process code per platform.** Orphans, ports, keys, a server that dies
  in the middle of a reply: Linux was tested, Windows and macOS were not.
- **Less control.** Sampling, the template, reasoning parsing and caching
  are the server's: where it is wrong (Inkling 2 always reasons; gpt-oss
  ignores `enable_thinking`), LibrIA can only pass options or override the
  template.
- **Not measured:** CUDA on the RTX 4080 SUPER, Windows at all, macOS.

None of these undoes the decision: what the server brings (architectures
within days, the models' own templates, reasoning apart, the cache across
conversations, the GPU, crash isolation) would each be a project of its
own on `llama-cpp-2`. But the first three points are costs LibrIA pays in
its own code, not risks the server removes.

## What the adapter found (task 4b.3, 2026-12-23)

Written with `crates/libria-llama-server`. The decision stands; these
points complete or correct the text above.

- **The executable is a launcher of 18 KB**: the engine is in the
  libraries beside it. A checksum of the executable alone would protect
  nothing, so one checksum stands for the list of all the engine's files
  (`SHA256SUMS`), and every file is checked before each start.
- **A chat template can be judged without a model**, which the
  Consequences thought impossible: `llama-server --chat-template-file
  <file> --help` exits with status 0 if it can apply it, 1 if not, in about
  10 ms. (`--version` does not look at it.) minijinja is not needed for it.
- **`GGML_TYPE_COUNT` is 144, but there are 37 types**: the numbers jump
  from 43 to 143. "Below the count" would accept a hundred types that do
  not exist, so the names and numbers are listed, the count only recorded.
- **Prompt reading is not silent:** the server sends a comment every
  `--sse-ping-interval` seconds while it reads a conversation, so silence
  means that it hangs. The comments come from its HTTP threads: a
  computation stuck in a GPU driver would not be noticed.
- **`--no-webui` is deprecated**: `--no-ui`.
- **More licences than listed above:** xxhash is BSD-2-Clause; the Vulkan
  backend carries glslang (BSD, MIT, Apache-2.0, and GPL-3 with the Bison
  exception), SPIRV-Tools and SPIRV-Headers; the Windows and macOS archives
  carry BoringSSL (Apache-2.0). The pin lists them all.
- **Building from source works**: 2 min 9 s on 12 cores for the CPU
  variant, without OpenSSL. Not tried with CUDA.
- **The pin is `engines/llama-server.toml`**, not `engine/llama-cpp.toml`.
  The GitHub build attestations are not checked, only the SHA-256.
- **Windows:** the Job Object is written with the `win32job` crate and
  compiles, but was never run. **macOS:** the server is not started.

## What the switch showed (2026-12-23, task 4b.4)

The desktop app runs GGUF models with `libria-llama-server` only;
`libria-llama` is gone.

- **The files of `models-dev/`, through the app** (its worker, its engines,
  a 4,096-token context), answered as in the table above, in French, after
  a short reasoning:

  | File | Vulkan: load, writing | CPU: load, writing |
  |---|---|---|
  | Qwen3.8-27B `UD-IQ1_S` | 4.9 s, 9.9 tokens/s | 3.3 s, 5.9 tokens/s |
  | Inkling-2-Mini `UD-IQ1_S` | 6.0 s, 19.5 tokens/s | 4.3 s, 13.5 tokens/s |
  | Inkling-2-Mini `UD-IQ1_M` | 5.2 s, 18.9 tokens/s | 3.6 s, 14.6 tokens/s |

  So did gpt-oss-20b and LFM3-Omni-2B; gpt-oss's eagle3 draft head was
  refused as it was imported; `gemma4-coding-Q2_K` writes gibberish, as in
  the spike. candle runs the safetensors folder.
- **Inkling 2 loads on Vulkan with 4,096 tokens too:** what crashed the GPU
  was the context `--fit` chose, not a context under 8,192.
- **The first engine's place is a workaround:** the app finds the server in
  the repository it was built from, until milestone 5.
- **Two user messages in a row** are joined into one before the engine gets
  them, whichever the engine, since Gemma's and Mistral's templates refuse
  them.
- **The census counts 150 usable GGUF repositories** of the 200 most
  downloaded, from 120, on the same facts
  ([report](../compat/census-2026-12-23.md)): what this decision expected.
  (146 in that report since task 4b.5, which no longer takes the drafts and
  the prediction heads of four repositories for models: their models are
  split, or too large for the machine.)
- **A clean build takes 69 s instead of 121** (`cargo build --workspace`),
  and 106 s instead of 145 for the release app, on the development machine,
  and needs neither `cmake` nor `clang`.
- **The companion check is one rule** (`HeaderFacts::refusal`, in the
  domain), on a header read by `libria-gguf`, at import as at load.

## What the reasoning needed (2026-12-23, task 4b.7)

- **Reasoning sent back.** No header field says whether a template reads an
  earlier reply's `reasoning_content`; the server is asked, once ready, by
  laying out a short conversation (`/apply-template`). Qwen3.8 and Inkling 2
  read it, gpt-oss and Qwen2.5 do not. It is sent only then, and only while
  a full reply still fits after it: with 4,096 tokens, two long reasonings
  would otherwise fill the window.
- **Reasoning turned off:** the same trial tells it, the two prompts being
  the same when the template ignores `enable_thinking`. Of the four, only
  Qwen3.8 obeys.
- **A budget is a start option** (`--reasoning-budget`), 1,024 tokens for
  replies of 2,048. Qwen3.8-27B `UD-IQ1_S`, going round in circles on
  17 × 23, was stopped there and answered.
- **Ending the reasoning needs a word.** Ended on demand with nothing more,
  that model went on thinking in its answer, `</think>` included, in 2
  replies of 12; with a sentence before the mark
  (`--reasoning-budget-message`, which applies on demand too), in none of 8.
- **`reasoning_end` is used after all**, against the decision above, but not
  for the harmony format, told by its `<|channel|>` mark: on gpt-oss it
  broke 3 replies of 5, and the budget alone 1 of 5. **A workaround tied to
  this build**, to try again at each update.
- **`length` stands for two limits**, `max_tokens` and the full window; the
  tokens written (`timings.predicted_n`) tell them apart.
- **A reply goes on** with `continue_final_message`, which wants
  `add_generation_prompt` false, from its answer or from its reasoning.

## The window follows the model and the machine (2026-12-24, task 4b.8)

**This amends the decision above**, which refused `--fit`'s choice of
context. The maintainer chose: the model's whole context, shortened only to
leave a tenth of the memory free (1 GiB at least), with no ceiling, and a
model refused when it lacks the memory for 16,384 tokens (or for its own
maximum, when shorter).

- **How:** `--ctx-size 0 --fit on --fit-ctx <shortest> --fit-target
  <margins>`. The window opened is read back from `/props`, never assumed.
- **What `--fit` does not see.** It compares the model with what each card
  says is free, or, without a card, with *all* the computer's memory, and
  knows nothing of what other programs hold of a memory they share. So the
  margin LibrIA gives (`window.rs`) holds three things: the tenth, what the
  others take, and the 2 GiB of conversations set aside (`--cache-ram`).
  Whether a card shares the memory is read in the Vulkan backend's log
  (`uma: 1`), whose words may change with a build; when it is not known, the
  margin counts as if it did.
- **Qwen3.8-27B `UD-IQ1_S`** (Vulkan, 62 GB machine): all its 262,144
  tokens, loaded in 7.5 to 13 s, 21.8 GiB in all; 27.5 GiB still available.
  The conversation of the ROADMAP's diagnosis point 4, stuck at 4,101 tokens,
  goes on, in the app too.
- **What the longer window costs.** The memory is taken as the model loads,
  whatever the length of the conversation: 16 GiB there.
- **The GPU crash of Inkling 2** with a very large window can come back, since
  there is no ceiling. When a load with a window `--fit` chose crashes or
  lacks memory, it is tried once more with the shortest window. **Tested with
  the fake server only**: the crash was not provoked again on the
  development machine, whose screen uses the same GPU.
- **An empty reply is the model's, not the window's.** Qwen3.8 `UD-IQ1_S`
  sometimes stops at once on that conversation: 3 times out of 28 with the
  sampling its file recommends and 1 out of 27 with the one before, the same
  counts with a window of 8,192 tokens as with 262,144.
- **The reasoning's budget goes with each request**
  (`reasoning_budget_tokens`), half of the longest reply, now that this one
  depends on the window. It replaces the start option of task 4b.7. (Too much:
  see the next section.)
- **Sampling:** `/props` gives the values the server uses but not where they
  come from; the file's own `general.sampling.*` tells which are the
  model's. Only the temperature, top-k, top-p and min-p are shown.
- **Counting:** `/v1/chat/completions/input_tokens` takes the same body as a
  reply and gives the exact count before the model reads anything.

## How hard and how long a model thinks (2026-12-24, after task 4b.8)

The maintainer tried Muse Glimmer 1.5 (30B, 3.1 bits, 7.2 tokens/s on the
development machine): a simple question took minutes, and "Skip to the
answer" did nothing. Three causes, and one consequence:

- **Nobody told it how hard to think.** Its template then asks for its
  hardest level, `xhigh`. "What is the capital of France?", in French, tried
  once per level on Muse Glimmer: the answer begins after 9 s at `low`, 26 s at `medium` and
  75 s at `xhigh`. LibrIA now asks for a level, low unless the user chooses
  another in the conversation. The levels come from `/props`
  (`chat_template_caps.reasoning_effort_levels`); the server refuses one the
  template does not know, so the nearest known is sent, under the model's name
  for it (Qwen3.8 calls its hardest level `xhigh`, and has no `high`).
- **A low effort has a cost for a model compressed to 1 bit.** Qwen3.8
  `UD-IQ1_S`, whose own default is `xhigh` too, stops at once more often: 11
  empty replies out of 36 at `low`, 6 of 35 at `medium`, none of 35 at
  `xhigh` (five short questions, the file's sampling). The error of an empty
  reply then advises a higher effort. No less compressed file of that model
  was at hand to tell whether it does the same.
- **Task 4b.8 let it think too long:** half of the longest reply, 8,192
  tokens, is 19 minutes at that speed. The budget is now the user's choice:
  1,024, 2,048 (the default) or 4,096 tokens, never more than half the reply.
- **Neither the button nor the budget worked.** The server's sampler ends a
  reasoning by its marks, which the parser of each format declares. In
  `b13368`, of the formats whose models think, only Muse Glimmer's and Muse
  Spark's declare none: `/v1/chat/completions/control` still answers
  `{"success": true}`. LibrIA recognises these templates by the marks
  llama.cpp itself looks for and gives the missing ones with each request
  (`reasoning_budget_start_tag`, `reasoning_budget_end_tags`), fields the
  server passes on to its sampler without documenting it. **A workaround tied
  to this build**, to try again at each update. The rules of a model that
  thinks (`just test-thinking`) pass on the real Muse Glimmer, which had never
  been tried on them; Muse Spark was tried with the fake server only.
- **What is left of the wait after "Skip to the answer"** is the end of the
  reasoning, which the model writes at its own speed: the sentence of task
  4b.7 and the marks. Muse Glimmer answered 4.7 s after the click with the
  sentence, 2.2 s with one of 7 tokens and 1.2 s with none, and well 15 times
  out of 15 with none, its marks saying that the answer is for the user: it
  goes without. The field must still be sent, empty: left out, the server
  ends nothing. The others keep the whole sentence (3.0 s on Qwen3.8
  `UD-IQ1_S`): with the short one, 2 answers of that model out of 17 went on
  thinking or replied to the sentence itself; with none, 4 were empty, beside
  the question or held `</think>`; with the whole one, 1 was empty. The
  page shows at once that the click was heard.
