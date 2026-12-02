# libria-store

The LibrIA storage adapter. It implements the `ConversationRepository`
port of `libria-application` on a SQLite database file, through the
[`rusqlite`](https://crates.io/crates/rusqlite) crate with SQLite bundled
(compiled into the app, so no system library is needed). No rusqlite type
appears in its public API: callers only see
`SqliteConversationRepository` and the port's own types.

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

## Schema

Two tables, created by migration 1 (`src/migrations/001_conversations.sql`)
and changed by migration 2 (`src/migrations/002_no_reply_in_progress.sql`):

- `conversations`: one row per conversation: id (UUID text), title,
  creation and update times (milliseconds since the Unix epoch), name of
  the model that last replied, and system prompt. Migration 1 also kept
  whether a reply was in progress at the time of the save; migration 2
  drops that column. A reply in progress cannot go on after a restart,
  and a conversation still marked as replying would refuse every
  message: a conversation is stored between turns (the domain's
  `ConversationParts` has no such part).
- `messages`: one row per user or assistant message, keyed by
  conversation and position, with its role, text and whether it was
  interrupted. Deleting a conversation deletes its messages
  (`ON DELETE CASCADE`).

Both are `STRICT` tables: SQLite refuses a value of the wrong type rather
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

- `tests/contract.rs` runs the `ConversationRepository` contract suite of
  `libria-application`, the same one the in-memory fake runs, so the two
  cannot drift apart.
- `tests/sqlite.rs` covers what is specific to SQLite: reopening the file,
  deleting messages with their conversation, WAL, and every failure
  reported as a port error.
- `src/schema.rs` tests the migrations: run twice, partly applied,
  failing halfway, newer than the app, and migration 2 on a file at
  version 1.
- `tests/sqlite.rs` also opens files as they may be found: an empty
  (0-byte) file, and a file at schema version 1 holding a conversation
  saved in the middle of a reply.
