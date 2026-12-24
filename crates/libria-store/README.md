# libria-store

The LibrIA storage adapter. It implements the `ConversationRepository`,
`ModelLibrary` and `DownloadList` ports of `libria-application` on one
SQLite database file, through the [`rusqlite`](https://crates.io/crates/rusqlite) crate
with SQLite bundled (compiled into the app, so no system library is
needed). No rusqlite type appears in its public API: callers only see
`SqliteConversationRepository`, `SqliteModelLibrary`,
`SqliteDownloadList` and the ports' own types.

## What it does

- `SqliteConversationRepository::open(path)` opens the file, creating it
  when missing. The caller chooses the path: the desktop app puts
  `libria.db` in the user's data folder. The folder must exist.
- On each open it turns on foreign keys (SQLite leaves them off per
  connection) and write-ahead logging (WAL), then applies the schema
  migrations the file lacks.
- `save` writes a conversation and its whole list of messages in one
  transaction, in place of the earlier version; `load` gives it back,
  between turns (a reply in progress is not stored, see below); `delete`
  removes it, and its messages with it.
- Dropping the store closes the file: SQLite then writes its
  write-ahead log back into it and deletes `libria.db-wal`. Until then,
  recent changes are only in that log; a process killed before is no
  danger, since the next open reads the log again.
- Translates every failure into a `RepositoryError`: SQLite's errors, a
  file made by a newer version of the app, and stored rows that break a
  domain rule (a file damaged or edited by another program) all become
  `StorageFailure`, with details meant for the log.

### The model library

- `SqliteModelLibrary::open(path)` opens the same file, with a
  connection of its own: the app gives both adapters the same path.
- `list` gives the models in the order they were added; `add` stores a
  model as given, in place of one at the same path, which keeps its
  place.
- `import` adds a model the user already has, where it is, without
  copying it: a GGUF file, or a safetensors model's folder. A file's
  header is read, a few megabytes, with
  [libria-gguf](../libria-gguf/README.md): a file that is not GGUF is
  `UnsupportedFormat`, whatever its extension; one that is damaged or cut
  short, or whose header proves that the engine cannot chat with it (a
  vision projector, part of a model, an embedding model, an architecture or
  a tensor type the engine does not know, no chat template) is `Unusable`,
  with the reason. The caller says what the engine can run. A split model is
  imported by its first part: the others are looked for beside it, by their
  names, checked and counted in its size, and a missing one is named. A folder must
  hold `config.json` and at least one `*.safetensors` file directly in
  it (links followed, as in a Hugging Face cache), or it is
  `UnsupportedFormat` too; its size is that of the files directly in
  it. Nothing there, or nothing readable, is `FileNotFound`.
- `remove` deletes the files the library wrote for a downloaded model
  (one already gone is no error), then a safetensors model's folder once
  empty, never an imported model's files, in one transaction with the
  row: when a file cannot be deleted, the model stays and the call
  fails, and removing it again deletes what is left. A file the user put
  in a downloaded model's folder stays, and so does the folder.
- `reconcile` looks for every model's file (GGUF) or folder
  (safetensors) and records in the `missing` column whether it is gone;
  models are never removed by it, so one whose file comes back (a drive
  plugged in again) is found again.
- Paths are stored as UTF-8 text; a path that is not valid UTF-8 is a
  `Storage` error. The window only ever sends UTF-8 paths.
- Every other failure becomes `LibraryError::Storage`, with details
  meant for the log.

### The list of downloads

- `SqliteDownloadList::open(path)` opens the same file, with a
  connection of its own.
- `replace` writes the downloads the user asked for and that have not
  ended, in order, in place of the earlier list, in one transaction;
  `load` gives them back. Each is the catalogue's model (repository,
  format, and each file's name, size and checksum) and the licence the
  user accepted. How far a download went is not stored: its files on
  disk say it.
- Every failure, a stored row that breaks a domain rule included,
  becomes `DownloadListError::Storage`, with details meant for the log.

## Schema

Six tables. Migration 1 (`src/migrations/001_conversations.sql`)
creates the first two, migration 2
(`src/migrations/002_no_reply_in_progress.sql`) changes them, migration
3 (`src/migrations/003_models.sql`) adds the third, migration 4
(`src/migrations/004_downloads.sql`) the fourth, and migration 5
(`src/migrations/005_model_files.sql`) moves the files of models and
downloads to the last two, every model and download kept until then
becoming a GGUF file. Migration 6 (`src/migrations/006_reasoning.sql`)
gives replies their reasoning and what cut them, and conversations their
choice to let the model think, and migration 7
(`src/migrations/007_thinking_choice.sql`) adds how hard and how long:

- `conversations`: one row per conversation: id (UUID text), title,
  creation and update times (milliseconds since the Unix epoch), name of
  the model that last replied, system prompt, and whether the model may
  think there, how hard (`low`, `medium` or `high`) and how long at most
  (`short`, `medium` or `long`). Migration 1 also kept
  whether a reply was in progress at the time of the save; migration 2
  drops that column. A reply in progress cannot go on after a restart,
  and a conversation still marked as replying would refuse every
  message: a conversation is stored between turns (the domain's
  `ConversationParts` has no such part).
- `messages`: one row per user or assistant message, keyed by
  conversation and position, with its role, its text, and for a reply its
  reasoning and why it was cut (`stopped`, `max_tokens` or `full_context`,
  the last two with the limit met, in tokens). Migration 6 moved the
  reasoning of older replies, kept between `<think>` tags, out of their
  text. Deleting a conversation deletes its messages
  (`ON DELETE CASCADE`).
- `models`: one row per model of the library, numbered in the order they
  were added, with its path (unique; a file or a folder), format
  (`gguf` or `safetensors`), size, time added and whether it was missing
  last time. A downloaded model also has the repository it came from and
  its licence; for an imported one these are NULL.
- `model_files`: the files the library wrote for a downloaded model, in
  order, the main one first: name in the repository, size, and the
  checksum the catalogue gave, a SHA-256 or a Git blob id (a `CHECK`
  makes exactly one set). Removing a model removes its rows
  (`ON DELETE CASCADE`).
- `downloads`: one row per download asked for and not ended, numbered
  in the order asked, with the repository, the format and the licence
  accepted, NULL when the repository declared none.
- `download_files`: the files of each download, as `model_files` holds
  a model's.

All six are `STRICT` tables: SQLite refuses a value of the wrong type rather
than storing it anyway.

## Migrations

The file records its schema version in SQLite's `user_version` (0 in a
new file). On open, the migrations it lacks run in order, all in one
transaction with the new version: either all are applied or none is. A
file at a version newer than the app knows is refused and left as it is,
so an older app never damages a newer one's data.

To change the schema, add a script `src/migrations/00N_what.sql` and
append it to `MIGRATIONS` in `src/schema.rs`. Never edit a script that
was released: users' files have already run it.

## Tests

`just test` runs them all, on temporary files:

- `tests/contract.rs` runs the `ConversationRepository`, `ModelLibrary`
  and `DownloadList` contract suites of `libria-application`, the same ones
  the in-memory fakes run, so the two cannot drift apart. The library's
  rules write and delete files in a temporary folder.
- `tests/library.rs` covers what is specific to the SQLite library:
  reopening the file, sharing it with the conversations, a folder
  imported, a file that cannot be deleted, a path that is not UTF-8,
  damaged rows, and every failure reported as a port error.
- `tests/sqlite.rs` covers what is specific to SQLite: reopening the file,
  deleting messages with their conversation, WAL, and every failure
  reported as a port error.
- `src/schema.rs` tests the migrations: run twice, partly applied,
  failing halfway, newer than the app, migration 2 on a file at
  version 1, migration 3 on a file at version 2, migration 4 on a file
  at version 3, migration 5 on a file at version 4, and migration 6 on a
  file at version 5.
- `tests/downloads.rs` reopens the list, and shares its file with the
  library.
- `tests/sqlite.rs` also opens files as they may be found: an empty
  (0-byte) file, and a file at schema version 1 holding a conversation
  saved in the middle of a reply.
