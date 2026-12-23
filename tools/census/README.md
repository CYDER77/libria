# libria-census

Counts how many of the Hugging Face hub's most downloaded models LibrIA can
run, with the verdict the app itself uses (`libria_domain::judge`). A
developers' tool: it is never shipped with the app.

```sh
just census                 # the 200 most downloaded of each format, and the watch list
just census --offline       # judges the facts kept on disk again, without the network
just census --refresh       # asks the hub for every fact again
just census --top 50 --memory-gib 16
```

It writes `docs/compat/census-<date>.md`, a report: the share of each
verdict, of each reason a model is unusable, and of each warning, per
format; the architectures no engine runs; the watch list. Beside it,
`docs/compat/census-<date>.csv` gives one line per repository and format.

## What it judges

- The `--top` most downloaded GGUF repositories and as many safetensors
  ones (200 each by default), found by Discover's own searches through
  libria-hub's catalogue, so with its filters: GGUF repositories filed
  under writing text or under no task, safetensors ones filed under text
  generation.
- The repositories of `compat/watchlist.toml`, in every format they hold.

Each repository is judged by its best file (`Judgement::best`).

## Where the facts come from

From the hub's API only, never a model's weights or a file's header:
the repository's files and their sizes (the catalogue's listing), its
details (`/api/models/<id>` with `gguf`, `config`, `safetensors`, `gated`
and `downloads`), and its `chat_template.jinja` when it has one, unless the
repository is gated. Every answer is kept in `compat/cache/` (ignored by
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
- The hub gives no GGUF file's tensor types: they are not checked until
  LibrIA reads the files' headers (task 4b.6).
- The hub hides the checksums of a gated repository's large files from
  anyone not granted access, and the catalogue leaves such files out: a
  gated repository without a model file is counted as gated.
- The lists are the hub's at the time of the first run, then kept: use
  `--refresh` for today's.
