//! What the SQLite store does beyond the repository contract: the data
//! outlives the store, the database is set up as intended, and every
//! failure underneath reaches the caller as a port error.

// Clippy treats only `#[test]` functions as test code, not the helpers
// below; but this whole file is tests, where failing loudly is the point.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::fs;
use std::path::{Path, PathBuf};

use libria_application::ports::{ConversationRepository, RepositoryError};
use libria_domain::{Conversation, ConversationId, Timestamp};
use libria_store::SqliteConversationRepository;
use rusqlite::Connection;
use tempfile::TempDir;
use uuid::Uuid;

fn id(number: u128) -> ConversationId {
    ConversationId::from_uuid(Uuid::from_u128(number))
}

fn at(millis: i64) -> Timestamp {
    Timestamp::from_unix_millis(millis)
}

/// A conversation where the user asked something and the model replied.
fn conversation(number: u128) -> Conversation {
    let mut conversation = Conversation::new(id(number), at(0));
    conversation.add_user_message("Hello", at(10)).unwrap();
    conversation.start_reply().unwrap();
    conversation.complete_reply("Hi!", at(20)).unwrap();
    conversation
}

/// A temporary folder, removed at the end of the test, and the path of a
/// database file in it.
fn database_file() -> (TempDir, PathBuf) {
    let folder = TempDir::new().unwrap();
    let path = folder.path().join("libria.db");
    (folder, path)
}

fn open(path: &Path) -> SqliteConversationRepository {
    SqliteConversationRepository::open(path).unwrap()
}

/// A connection of the test's own to the store's file, to look at the
/// tables or damage them, as another program could.
fn raw(path: &Path) -> Connection {
    Connection::open(path).unwrap()
}

fn is_storage_failure<T>(result: Result<T, RepositoryError>) -> bool {
    matches!(result, Err(RepositoryError::StorageFailure(_)))
}

#[test]
fn reopening_the_file_gives_back_the_same_conversations() {
    let (_folder, path) = database_file();
    let mut store = open(&path);
    store.save(&conversation(1)).unwrap();
    store.save(&conversation(2)).unwrap();
    let summaries = store.list_summaries().unwrap();
    drop(store);

    let reopened = open(&path);

    assert_eq!(reopened.load(id(1)), Ok(conversation(1)));
    assert_eq!(reopened.load(id(2)), Ok(conversation(2)));
    assert_eq!(reopened.list_summaries(), Ok(summaries));
}

#[test]
fn deleting_a_conversation_deletes_its_messages() {
    let (_folder, path) = database_file();
    let mut store = open(&path);
    store.save(&conversation(1)).unwrap();
    store.save(&conversation(2)).unwrap();

    store.delete(id(1)).unwrap();

    let messages_left: Vec<String> = raw(&path)
        .prepare("SELECT conversation_id FROM messages")
        .unwrap()
        .query_map([], |row| row.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    let kept = id(2).as_uuid().to_string();
    assert_eq!(messages_left, [kept.clone(), kept]);
}

#[test]
fn the_database_uses_write_ahead_logging() {
    let (_folder, path) = database_file();
    let _store = open(&path);

    let mode: String = raw(&path)
        .pragma_query_value(None, "journal_mode", |row| row.get(0))
        .unwrap();

    assert_eq!(mode, "wal");
}

#[test]
fn an_empty_file_is_set_up_as_a_new_database() {
    let (_folder, path) = database_file();
    fs::write(&path, "").unwrap();

    let mut store = open(&path);
    store.save(&conversation(1)).unwrap();

    assert_eq!(store.load(id(1)), Ok(conversation(1)));
}

#[test]
fn a_database_at_schema_version_1_opens_with_its_conversations_ready_for_a_message() {
    let (_folder, path) = database_file();
    // A file as the first schema left it, with a conversation saved while
    // the model was replying, which that schema could record.
    let old = raw(&path);
    old.execute_batch(include_str!("../src/migrations/001_conversations.sql"))
        .unwrap();
    old.pragma_update(None, "user_version", 1).unwrap();
    old.execute_batch(&format!(
        "INSERT INTO conversations (id, title, created_at, updated_at, replying) \
         VALUES ('{id}', 'Hello', 0, 10, 1); \
         INSERT INTO messages (conversation_id, position, role, text, interrupted) \
         VALUES ('{id}', 0, 'user', 'Hello', 0);",
        id = id(1).as_uuid()
    ))
    .unwrap();
    drop(old);

    let mut store = open(&path);
    let mut stored = store.load(id(1)).unwrap();
    stored.add_user_message("Are you there?", at(20)).unwrap();
    store.save(&stored).unwrap();

    let texts: Vec<String> = store
        .load(id(1))
        .unwrap()
        .messages()
        .iter()
        .map(|message| message.text().to_owned())
        .collect();
    assert_eq!(texts, ["Hello", "Are you there?"]);
}

#[test]
fn a_file_that_is_not_a_database_is_a_storage_failure() {
    let (_folder, path) = database_file();
    fs::write(
        &path,
        "This is not a database, but it is long enough to look like a file header.",
    )
    .unwrap();

    assert!(is_storage_failure(SqliteConversationRepository::open(
        &path
    )));
}

#[test]
fn a_file_in_a_missing_folder_is_a_storage_failure() {
    let (_folder, path) = database_file();
    let path = path.with_file_name("missing").join("libria.db");

    assert!(is_storage_failure(SqliteConversationRepository::open(
        &path
    )));
}

#[test]
fn a_database_from_a_newer_app_is_a_storage_failure() {
    let (_folder, path) = database_file();
    drop(open(&path));
    raw(&path).pragma_update(None, "user_version", 99).unwrap();

    assert!(is_storage_failure(SqliteConversationRepository::open(
        &path
    )));
}

#[test]
fn a_stored_conversation_that_breaks_a_domain_rule_is_a_storage_failure() {
    let (_folder, path) = database_file();
    let mut store = open(&path);
    store.save(&conversation(1)).unwrap();

    raw(&path)
        .execute("UPDATE messages SET text = '  ' WHERE position = 0", [])
        .unwrap();

    assert!(is_storage_failure(store.load(id(1))));
}

#[test]
fn a_stored_id_that_is_not_a_uuid_is_a_storage_failure() {
    let (_folder, path) = database_file();
    let store = open(&path);

    raw(&path)
        .execute(
            "INSERT INTO conversations (id, created_at, updated_at) \
             VALUES ('not a uuid', 0, 0)",
            [],
        )
        .unwrap();

    assert!(is_storage_failure(store.list_summaries()));
}

#[test]
fn a_database_failure_in_any_call_is_a_storage_failure() {
    let (_folder, path) = database_file();
    let mut store = open(&path);
    store.save(&conversation(1)).unwrap();

    raw(&path)
        .execute_batch("DROP TABLE messages; DROP TABLE conversations;")
        .unwrap();

    assert!(is_storage_failure(store.save(&conversation(2))));
    assert!(is_storage_failure(store.load(id(1))));
    assert!(is_storage_failure(store.list_summaries()));
    assert!(is_storage_failure(store.delete(id(1))));
}
