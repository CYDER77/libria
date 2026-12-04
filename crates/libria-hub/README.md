# libria-hub

The LibrIA model catalogue adapter. It implements the `ModelCatalog` and
`ModelDownloader` ports of `libria-application` on the
[Hugging Face hub](https://huggingface.co), through the official
[`hf-hub`](https://crates.io/crates/hf-hub) crate (version 1). No type of
hf-hub, reqwest or tokio appears in its public API: callers only see
`HubClient`, `HubOptions`, `HubCatalog`, `HubDownloader`, `HubError`,
`PRIVATE_ENVIRONMENT` and the ports' own types.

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
  holding a GGUF file), those it tags `safetensors` and files under text
  generation (`pipeline_tag=text-generation`, which leaves out image,
  audio and embedding models), or both, most downloaded first, with
  their formats, licence (read from the `license:` tag), download count,
  gated status and architecture (`model_type` in the `config.json` the
  hub gives with the results).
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
  | Gated repository, access not granted            | (listing works)      | `AccessDenied`        |
  | Connection dropped, other server error          | `Unavailable`        | `Network`             |
  | Disk error, unsafe file name                    |                      | `Storage`             |

  Without a token the hub answers 401 both for a missing repository and
  for a private one, so they cannot be told apart. A gated file is told
  apart by the hub's `X-Error-Code: GatedRepo`.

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
- **Search cursors are positions.** The hub pages its search with its
  own cursors, but hf-hub follows them itself and exposes none. A cursor
  here is the number of results already given: each page asks the hub
  for that many results plus the page, and skips the first ones. A
  workaround: later pages cost more, and a repository can be given twice,
  or skipped, if the hub's order changes between two pages.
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
- **The file listing follows the next page only on the hub's site.** The
  hub gives the next page of a listing in a `Link` header; one leading
  elsewhere (another host, port or scheme) is refused as `Unavailable`.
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
  each update. The file listing never sends a token.
- **Weight.** hf-hub always includes its Xet transfer crates (`hf-xet`)
  and a TLS stack compiled from C (`aws-lc-sys`, with cmake): about 280
  crates, which lengthens a clean build.

## Tests

`just test` runs them all, with no network:

- `tests/support/mod.rs` is a fake hub: a small HTTP server on
  127.0.0.1, written on `std::net`, that answers like the real hub
  (search, file listing, `HEAD` and `GET` with ranges, 401 for a missing
  or private repository, 401 `GatedRepo` for a gated file) and can be
  told to answer 429, stay silent, drop a connection mid-file or ignore
  ranges. It records every request.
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
- `tests/privacy.rs`, alone in its test binary because it changes the
  environment, sets `HF_TOKEN` and `PRIVATE_ENVIRONMENT`, then checks
  that neither a search nor a download sends an `Authorization` header.

`just test-hub` runs `tests/real_hub.rs` against huggingface.co (network
needed): search, file listing, a download cancelled, resumed and checked,
and a missing file, all on `ggml-org/tiny-llamas`, whose
`stories260K.gguf` weighs about 1 MB.
