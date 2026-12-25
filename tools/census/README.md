# libria-census

Counts how many of the Hugging Face hub's most downloaded models LibrIA can
run, with the verdict the app itself uses (`libria_domain::judge`). A
developers' tool: it is never shipped with the app.

```sh
just census                 # the 200 most downloaded of each format, and the watch list
just census --offline       # judges the facts kept on disk again, without the network
just census --refresh       # asks the hub for every fact again
just census --top 50 --memory-gib 16
just census --deep          # reads one file header per GGUF repository too
```

It writes `docs/compat/census-<date>.md`, a report: the share of each
verdict, of each reason a model is unusable, and of each warning, per
format; the architectures no engine runs; the watch list. Beside it,
`docs/compat/census-<date>.csv` gives one line per repository and format.
A deep census writes `census-<date>-deep.md` and `.csv`, so that the two of
a day can be compared, and lists the verdicts the headers changed.

## What it judges

- The `--top` most downloaded GGUF repositories and as many safetensors
  ones (200 each by default), found by Discover's own searches through
  libria-hub's catalogue, so with its filters: GGUF repositories filed
  under writing text or under no task, safetensors ones filed under text
  generation.
- The repositories of `compat/watchlist.toml`, in every format they hold.

Each repository is judged by its best file (`Judgement::best`).

## Where the facts come from

From the hub's API, never a model's weights: the repository's files and
their sizes (the catalogue's listing), and its details
(`/api/models/<id>` with `gguf`, `config`, `safetensors`, `baseModels`,
`gated` and `downloads`), read by libria-hub's `RepositoryDetails` as the app does.

With `--deep`, the header of each GGUF repository's best file too, by the
catalogue's `read_header`: its first megabytes, 32 MiB at most, which give
its tensor types, its architecture, its chat template, and tell a companion
whose name does not. One header per repository, the best file being chosen
on the hub's facts, or one per part when that file is split, each part
having weights of its own; the bits its weights really take replace what its
name says of its quantization; none for a gated repository, nor when that file
is a companion or lacks some of its parts, already refused. The first deep
census took
three minutes on 2026-12-23, for 178 headers of the GGUF list, one after the
other: 8 to 16 MB of most files, so some 2 GB in all by that estimate. Only
what the headers say is kept (`header-<checksum of the file>.json`), as read by the
libria-gguf of that day: after a change of what it reads, use `--refresh`.

Every answer is kept in `compat/cache/` (ignored by
Git), one folder per repository, so that a census after a change of the
code needs no network and judges the same facts: `--offline` makes sure of
it. A failed request is tried again, after the wait the hub asks for when
it rate-limits.

The engines' abilities come from their own crates (`LlamaServerDescription`,
`CandleDescription`): the architectures, tensor types and compressions
they know, and the check each makes of a chat template when a model loads.

The memory is the whole memory of the machine the census runs on, or the
one `--memory-gib` gives.

## Limits

- The hub sums up a single GGUF file of each repository (its
  architecture and chat template), found by its size. The census takes
  those facts for every model file of the repository, unless that file is
  a companion (a vision projector or a prediction head): then they are not
  known and the models are not judged.
- The hub gives no GGUF file's tensor types: without `--deep`, only the
  quantization label of the file's name is checked.
- A header speaks for its file only. When it refuses a repository's best
  file, another file of the same repository may still run: the deep census
  does not look.
- The hub hides the checksums of a gated repository's large files from
  anyone not granted access, and the catalogue leaves such files out: a
  gated repository without a model file is counted as gated. The census asks
  as a user without a token, and judges such a repository no further: once
  the user is let in, LibrIA may still not run it, by its architecture for
  example (the table gives it).
- The lists are the hub's at the time of the first run, then kept: use
  `--refresh` for today's.
