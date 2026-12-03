# libria-hub

The LibrIA model catalogue adapter. It implements the `ModelCatalog` and
`ModelDownloader` ports of `libria-application` on the
[Hugging Face hub](https://huggingface.co), through the official
[`hf-hub`](https://crates.io/crates/hf-hub) crate (version 1). No type of
hf-hub, reqwest or tokio appears in its public API: callers only see
`HubClient`, `HubOptions`, `HubCatalog`, `HubDownloader`, `HubError` and
the ports' own types.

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
  holding a GGUF file), most downloaded first, with their licence (read
  from the `license:` tag), download count and gated status.
- **Listing a repository's files** gives its GGUF files, folders
  included, with their size and the SHA-256 the hub publishes. A GGUF
  file stored in Git rather than Git LFS has no published SHA-256 and is
  left out.
- **Downloading** writes `<models_dir>/<owner>/<name>/<path in the
  repository>`, never into the Hugging Face cache other tools share. The
  caller chooses `models_dir`. While incomplete, the file is
  `<file>.part`, renamed once every byte is there. The progress is
  reported after each piece received; returning `Break` stops at once.
  The next download asks the hub only for the missing bytes (an HTTP
  `Range` request) and computes the SHA-256 of the whole file, kept
  bytes included. A repository or file name that would lead out of the
  models folder (`..`, an absolute path) is refused before anything is
  asked.
- **Abandoned downloads**: `discard_partials_written_before(cutoff)`
  deletes every `.part` file of the models folder, at any depth, last
  modified before the cutoff, and gives their paths. Complete files and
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
- **Timeouts.** reqwest sets none by default, so the crate gives hf-hub
  its own client with a connection timeout and a read timeout (silence
  between two reads), not a total timeout: a model download can rightly
  take hours.
- **Tokens.** None are supported yet. hf-hub reads one by itself from
  `HF_TOKEN` or `~/.cache/huggingface/token` (left by Hugging Face's
  command-line tool), and offers no way to stop it short of setting
  `HF_HUB_DISABLE_IMPLICIT_TOKEN` in the environment. So a user who
  logged in with that tool may download gated files they were granted.
  The file listing never sends a token.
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
  range, unsafe names, every failure as a typed error, and which files
  the deletion of abandoned downloads leaves alone (it dates them with
  their real modification time).

`just test-hub` runs `tests/real_hub.rs` against huggingface.co (network
needed): search, file listing, a download cancelled, resumed and checked,
and a missing file, all on `ggml-org/tiny-llamas`, whose
`stories260K.gguf` weighs about 1 MB.
