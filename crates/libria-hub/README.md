# libria-hub

The LibrIA model catalogue adapter. It implements the `ModelCatalog`,
`ModelDownloader` and `CatalogAccounts` ports of `libria-application` on the
[Hugging Face hub](https://huggingface.co), through the official
[`hf-hub`](https://crates.io/crates/hf-hub) crate (version 1). No type of
hf-hub, reqwest or tokio appears in its public API: callers only see
`HubClient`, `HubOptions`, `HubCatalog`, `HubDownloader`, `HubAccounts`, `HubError`,
`PRIVATE_ENVIRONMENT`, `RepositoryDetails` (what the hub says of a
repository, for the census) and the ports' own types.

The desktop app searches with `HubCatalog`, downloads with
`HubDownloader` on a thread of its own, and deletes abandoned partial
downloads at start-up; `HubCatalog::page_url` gives the address of a
repository's page, where the user reads its licence.

## What it does

- `HubClient::new(&HubOptions::default())` sets up a connection to
  huggingface.co: 10 seconds to connect, 30 seconds of silence at most,
  3 retries for failures that may pass. Nothing is sent until a port is
  called. `HubCatalog::new(client)` and
  `HubDownloader::new(client, models_dir)` share it.
- **Search** lists the repositories the hub tags `gguf` (every repository
  holding a GGUF file) and files under a task that writes text
  (`text-generation`, `image-text-to-text`) or under none, as many good
  chat models are; those it tags `safetensors` and files under text
  generation (`pipeline_tag=text-generation`, asked of the hub); or
  both, most downloaded first. Speech, image, video and embedding models
  are left out: the hub filters by one task at a time, so the GGUF
  repositories of other tasks are left out here, and the search reads on
  through the hub's pages until its page is full. Each result comes with
  its formats, licence (read from the `license:` tag), download count,
  file names, and the facts its models are judged by: gated status and, for
  each format, the architecture, the chat template and the types of the
  weights. For GGUF they are what the hub read in one of the repository's
  files (`gguf`), whose size it gives (`totalFileSize`); it does not give
  that file's tensor types. For safetensors they come from its
  configuration (`config`: `model_type`, `architectures`,
  `quantization_config`, the tokenizer's `chat_template`, and
  `chat_template_jinja`, the text of `chat_template.jinja`) and from
  `safetensors.parameters`, how many numbers of each type its weights hold.
  The hub sums up `config.json`: neither `torch_dtype` nor what a multimodal
  model says of the text model inside it (`text_config`) is there, but for
  its compression. So the types come from the weights, and such a model goes
  by its own `model_type`.
- **Compressed safetensors weights** are told by `quant_method` (`gptq`,
  `awq`, `fp8`…). Some models name none: MLX's, whose weights hold `U32`
  numbers, are said to be `mlx`, others mostly made of whole numbers go by
  their type (`U8`), and one that only gives its `bits` by them (`4-bit`).
- **The GGUF versions of a model** (`gguf_versions`) are the repositories
  tagged both `gguf` and `base_model:quantized:<repository>`, the tag the hub
  makes from what their publishers declare:
  `GET /api/models?filter=gguf&filter=base_model:quantized:<repository>`.
  The hub's pages write `?other=…` instead, which the API ignores: it then
  lists every model. Seen on 2026-12-24. What a repository was itself made
  from is in `baseModels`.
- **The facts of one repository** are the same, asked of
  `GET /api/models/{id}` with the same fields.
- **Reading a GGUF file's header** asks for its first mebibyte (an HTTP
  `Range` request), then for twice as many bytes, or as many as
  `libria-gguf` says it needs, until the header is whole: 32 MiB at most,
  past which the header is given up (`None`). The bytes already received
  are not asked again, and nothing is written to disk. The longest header
  seen on the hub on 2026-12-23 took 15.8 MB; most chat models' take 5 to
  13 MB.
- **What a conversation takes** (`conversation_memory`) is one small request:
  the first 64 KiB of a GGUF file, where the sizes of its attention come
  before its vocabulary, or a safetensors model's `config.json` (1 MiB at
  most), its keys and values counted on 2 bytes each. A size not found there
  is not known, never guessed. 64 KiB were enough for the ten files tried on
  2026-12-24.
- **Listing a repository's files** gives every file, folders included,
  with its size and its checksum: the SHA-256 the hub publishes for a
  file stored with Git LFS (model weights), the Git blob id for a small
  file stored in Git itself (`config.json`, the tokenizer). The
  application picks the models from them. A file whose checksum the hub
  does not give right is left out.
- **Downloading** writes `<models_dir>/<owner>/<name>/<path in the
  repository>`, never into the Hugging Face cache other tools share. The
  caller chooses `models_dir`. While incomplete, the file is
  `<file>.part`, renamed once every byte is there. The progress is
  reported after each piece received; returning `Break` stops at once.
  A GGUF file's header is told as soon as the bytes on disk hold it, those
  of an earlier download included, without another request; bytes that
  are no GGUF header make a damaged one. A header that cannot be read back
  from the disk is only logged: the model is checked again before it loads.
  While nothing arrives (the hub is slow or silent), the progress is
  asked again every quarter second, so a pause or a cancel never waits
  for the network. The next download asks the hub only for the missing
  bytes (an HTTP `Range` request) and computes the checksum of the whole
  file, kept bytes included: its SHA-256, or its Git blob id (the SHA-1
  of `blob <size>\0` then its bytes) for a file kept in Git. A complete
  file already there, of the catalogue's size, is read back for its
  checksum without asking the hub: the app may have closed after a
  download, before its model entered the library. `bytes_on_disk` counts
  such a file whole, a partial one by its size. A
  repository or file name that would lead out of the models folder
  (`..`, an absolute path) is refused before anything is asked, written
  or deleted.
- **The SHA-256 of the kept bytes is saved** beside the partial file,
  in `<file>.part.state`, when a download stops or fails and every
  128 MiB, so that a resume does not read back gigabytes it already
  hashed: it reads only the bytes after the saved state (at most
  128 MiB after a kill). The state is sha2's own (`SerializableState`,
  stable within its 0.11 series); the file records its format, the
  bytes it covers and a checksum of itself, and is ignored, the bytes
  being read back, when any of them does not match or it covers more
  bytes than the file has. Should the final SHA-256 still differ from
  the catalogue's after taking up a saved state, the whole file is read
  back before anything is decided: a bad state never costs a download.
  The Git blob id of a file kept in Git is not saved: such files weigh a
  few megabytes, and are read back.
  Reading bytes back asks the progress again after each mebibyte, so it
  can be stopped too. The state is deleted with its file (once
  complete, cancelled or abandoned).
- **Abandoned downloads**: `discard_partials_written_before(cutoff)`
  deletes every `.part` file of the models folder, at any depth, last
  modified before the cutoff, with its saved checksum, and gives their
  paths; a saved checksum left alone that old goes too. Complete files and
  other files are never touched, links are not followed, and a models
  folder not made yet holds nothing. The application decides the cutoff
  (three days before now).
- **Failures** become the ports' typed errors:

  | What happened                                   | Catalogue            | Download              |
  |-------------------------------------------------|----------------------|-----------------------|
  | Nothing answers (no network, unknown address)   | `Offline`            | `Offline`             |
  | The hub stops answering                         | `TimedOut`           | `TimedOut`            |
  | 429, too many requests                          | `RateLimited`        | `RateLimited`         |
  | Missing or private repository or file           | `RepositoryNotFound` | `NotFound`            |
  | Gated repository, no token to send              | `AccessRefused(NoToken)`          | the same |
  | Gated repository, the token sent is not accepted, or may not read gated repositories | `AccessRefused(TokenRefused)` | the same |
  | Gated repository, the token's account not let in | `AccessRefused(TermsNotAccepted)` | the same |
  | Connection dropped, other server error          | `Unavailable`        | `Network`             |
  | Disk error, unsafe file name                    |                      | `Storage`             |

  Without a token the hub answers 401 both for a missing repository and
  for a private one, so they cannot be told apart. A gated file is told
  apart by the hub's `X-Error-Code: GatedRepo`. The hub answers a token it
  does not know as it answers none (401, seen on 2026-12-24): that one was
  sent makes it refused. A 403 with `GatedRepo` is an account that was not let
  in, a 403 without it a token whose permissions lack gated repositories
  (from Hugging Face's own client and forum, not seen here yet).
- **Whether a gated repository lets the user in** (`check_access`) is asked of
  `GET /api/models/{id}/auth-check`, which hf-hub's Python sibling uses for
  it, before anything is listed.
- **The user's account** (`HubAccounts`) is asked of `GET /api/whoami-v2`:
  its name, and whether the token may read gated repositories, as every token
  does but a fine-grained one without that permission. The rest of the answer,
  an email address among it, is not read. It also gives the addresses of the
  pages where the user makes a read-only token and revokes theirs.

## Design choices

- **Async inside, blocking outside.** The ports block until done.
  hf-hub's blocking API cannot resume nor cancel a download: it rewrites
  the whole file, and its progress cannot stop it. Its async API can read
  a byte range one piece at a time, so this crate owns a tokio runtime
  (`src/runtime.rs`) and waits on it for each call (`block_on`). The
  runtime lives on a small thread of its own, so dropping the client
  inside async code does not panic. **Call the ports from a plain
  thread**, never from async code: tokio panics when a runtime thread
  blocks.
- **The file listing bypasses hf-hub.** hf-hub 1.0.0 cannot give the
  SHA-256 the hub publishes: its tree listing reads the field `sha256`
  where the hub sends `oid`, and its file metadata follows the redirect
  to the download server, whose ETag is the Xet hash, not the SHA-256.
  So `list_files` asks `GET /api/models/{id}/tree/main?recursive=true`
  itself, with the same HTTP client. Not retried, unlike hf-hub's
  requests. To revisit when hf-hub is fixed.
- **The search bypasses hf-hub too.** hf-hub 1.0.0's model listing
  cannot ask for the architecture of a repository's GGUF files: the hub
  gives it only through its `expand` parameter, which hf-hub does not
  send. So `search` asks `GET /api/models` itself, with the same HTTP
  client, the fields it reads named one by one (`expand=downloads`,
  `tags`, `pipeline_tag`, `siblings` for the file names, `gated`, `gguf`,
  `config`, `safetensors`, `baseModels`), and follows the
  hub's pages through their `Link` header, as the file listing does. Not
  retried, unlike hf-hub's requests; the wait the hub asks for when it
  refuses too many requests (`Retry-After`) now reaches the app. To
  revisit when hf-hub can ask for these fields.
- **Search cursors are positions.** A page of this catalogue does not
  end where one of the hub's does: some results are left out, and a
  search in any format merges two lists. So a cursor here is a position
  in the hub's results, those left out counted: each page asks the hub
  again from its first result, for that many results plus the page, and
  reads on through the hub's pages until its page is full. A workaround:
  later pages cost more, and a repository can be given twice, or
  skipped, if the hub's order changes between two pages.
- **A search in both formats is two searches, merged.** The hub's search
  takes one tag, and cannot ask for one tag or another. So a search in
  any format asks for the GGUF repositories and the safetensors ones,
  and merges them, most downloaded first; a repository offering both is
  given once. Its cursor holds a position in each list ("12,8"). A
  workaround with the same costs as the positions above, twice; to
  replace if the hub ever searches several tags at once.
- **SHA-1 for the small files.** The hub publishes no SHA-256 for a file
  stored in Git rather than Git LFS, only its Git blob id, a SHA-1. SHA-1
  is broken against a forger, but here it only checks that the bytes
  received over HTTPS are those the hub listed, as Git does: the same
  trust as the SHA-256 of the weights, given by the same hub.
- **Timeouts.** reqwest sets none by default, so the crate gives hf-hub
  its own client with a connection timeout and a read timeout (silence
  between two reads), not a total timeout: a model download can rightly
  take hours. Files stored on Hugging Face's Xet service, most model
  files today, go through `hf-xet` instead, whose own HTTP client
  `HubOptions` does not reach: hf-hub 1.0.0 passes it no settings, so it
  keeps its defaults (60 seconds to connect, 300 seconds of silence).
- **The search and the file listing follow the next page only on the
  hub's site.** The hub gives the next page of a listing in a `Link`
  header; one leading elsewhere (another host, port or scheme) is
  refused as `Unavailable`. An empty page ends a search, whatever its
  `Link` says.
- **Tokens and telemetry: none, through the environment.** hf-hub reads
  a token by itself from `HF_TOKEN` or `~/.cache/huggingface/token`
  (left by Hugging Face's command-line tool) and sends it with every
  request; hf-xet reports transfer statistics to the hub unless told
  not to. Both read these settings only from the environment, and their
  builders offer no way to turn them off. So the crate exports
  `PRIVATE_ENVIRONMENT` (`HF_HUB_DISABLE_IMPLICIT_TOKEN=1` and
  `HF_HUB_DISABLE_TELEMETRY=1`), which the app must set before any
  thread starts: the desktop app does it first thing in `main`. A
  workaround, to replace with builder settings once hf-hub offers them;
  the telemetry opt-out was read in hf-xet 1.8.1's source
  (`TELEMETRY_OPT_OUT_VARS`), which calls it temporary, so check it at
  each update.
- **The user's own token, only where it is needed.** The app gives
  `HubClient::with_token` a function that finds the token the user saved.
  Every request first goes without it; only one the hub refuses for want of
  it (401 `GatedRepo`) goes a second time with it, so that searches and public
  repositories stay anonymous. A gated repository costs one more request for
  that. The token is looked up on the caller's thread, outside async code,
  since a keychain may block. It is sent to the hub's own address only, never
  to the servers it redirects downloads to, and never written to the log.
- **Weight.** hf-hub always includes its Xet transfer crates (`hf-xet`)
  and a TLS stack compiled from C (`aws-lc-sys`, with cmake): about 280
  crates, which lengthens a clean build.

## Tests

`just test` runs them all, with no network:

- `tests/support/mod.rs` is a fake hub: a small HTTP server on
  127.0.0.1, written on `std::net`, that answers like the real hub
  (search with only the fields `expand` names, in pages linked by a
  `Link` header, file listing, `HEAD` and `GET` with ranges, 401 for a
  missing or private repository, 401 `GatedRepo` for a gated file) and
  can be told to answer 429, stay silent, drop a connection mid-file,
  ignore ranges, file a repository under a task or give small pages. It
  records every request.
- `tests/contract.rs` runs the `ModelCatalog` and `ModelDownloader`
  contract suites of `libria-application` against it, the same ones the
  in-memory fakes run, so the two cannot drift apart.
- `tests/catalog.rs` and `tests/downloader.rs` cover what is specific to
  the hub: what is asked, what is left out, where files go, resuming by
  range, a complete file found again, unsafe names (nothing asked,
  written or deleted), stopping while the hub stalls or has not
  answered and while kept bytes are read back, the saved checksum
  (taken up without reading the bytes back, ignored when it does not
  fit, never costing a download, deleted with its file), every failure as a typed error, and which files
  the deletion of abandoned downloads leaves alone (it dates them with
  their real modification time).
- `tests/token.rs` covers the user's token: sent only for a gated
  repository, after an anonymous refusal, and never to the server a download
  is redirected to; each refusal; whose it is, and the pages about it.
- `tests/privacy.rs`, alone in its test binary because it changes the
  environment, sets `HF_TOKEN` and `PRIVATE_ENVIRONMENT`, then checks
  that neither a search nor a download sends an `Authorization` header.

`just test-hub` runs `tests/real_hub.rs` against huggingface.co (network
needed): search with the GGUF architecture, the facts of a repository with
its chat template, a file's header, file listing, a download
cancelled, resumed and checked, and a missing file, all on
`ggml-org/tiny-llamas`, whose `stories260K.gguf` weighs about 1 MB; a
safetensors search and a small file kept in Git, on
`Qwen/Qwen2.5-0.5B-Instruct`; and a GGUF search that leaves out a
repository filed under `text-to-speech`.
