//! The database schema and its versions. The file records the version
//! it is at (SQLite's `user_version`, 0 in a new file); opening it applies
//! the migrations it lacks, in order.

use rusqlite::{Connection, TransactionBehavior};

use crate::error::StoreError;

/// The schema's migrations, oldest first: script number `n` (counting
/// from 1) takes the database from version `n - 1` to version `n`. Only
/// ever append to this list; a released script is never edited.
pub(crate) const MIGRATIONS: &[&str] = &[
    include_str!("migrations/001_conversations.sql"),
    include_str!("migrations/002_no_reply_in_progress.sql"),
    include_str!("migrations/003_models.sql"),
    include_str!("migrations/004_downloads.sql"),
    include_str!("migrations/005_model_files.sql"),
    include_str!("migrations/006_reasoning.sql"),
    include_str!("migrations/007_thinking_choice.sql"),
];

/// Applies the `migrations` the database at `connection` lacks, all in
/// one transaction: either every one of them is applied, or none is and
/// the database stays as it was. Refuses with
/// [`StoreError::NewerSchema`], changing nothing, a database at a version
/// beyond the last migration.
pub(crate) fn migrate(connection: &mut Connection, migrations: &[&str]) -> Result<(), StoreError> {
    // IMMEDIATE takes the write lock at once, so when two copies of the
    // app start together, the second waits and then finds nothing to do.
    let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let found: i64 = transaction.pragma_query_value(None, "user_version", |row| row.get(0))?;
    let latest = i64::try_from(migrations.len()).unwrap_or(i64::MAX);
    if found > latest {
        return Err(StoreError::NewerSchema { found, latest });
    }
    for (version, script) in (1..).zip(migrations) {
        if version > found {
            transaction.execute_batch(script)?;
        }
    }
    // `user_version` is part of the file, so the new version is saved by
    // the same commit as the migrations.
    transaction.pragma_update(None, "user_version", latest)?;
    // Dropping the transaction without committing, as every early return
    // above does, rolls it back.
    transaction.commit()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use rusqlite::Connection;

    use super::*;

    fn version(connection: &Connection) -> i64 {
        connection
            .pragma_query_value(None, "user_version", |row| row.get(0))
            .unwrap()
    }

    fn columns(connection: &Connection, table: &str) -> Vec<String> {
        connection
            .prepare("SELECT name FROM pragma_table_info(?1) ORDER BY cid")
            .unwrap()
            .query_map([table], |row| row.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap()
    }

    fn tables(connection: &Connection) -> Vec<String> {
        connection
            .prepare("SELECT name FROM sqlite_schema WHERE type = 'table' ORDER BY name")
            .unwrap()
            .query_map([], |row| row.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap()
    }

    #[test]
    fn a_new_database_gets_every_migration() {
        let mut connection = Connection::open_in_memory().unwrap();

        migrate(&mut connection, MIGRATIONS).unwrap();

        assert_eq!(version(&connection), 7);
        assert_eq!(
            tables(&connection),
            [
                "conversations",
                "download_files",
                "downloads",
                "messages",
                "model_files",
                "models"
            ]
        );
    }

    #[test]
    fn migration_2_drops_the_reply_in_progress_flag_and_keeps_the_conversations() {
        let mut connection = Connection::open_in_memory().unwrap();
        migrate(&mut connection, &MIGRATIONS[..1]).unwrap();
        connection
            .execute(
                "INSERT INTO conversations (id, created_at, updated_at, replying) \
                 VALUES ('saved mid-reply', 0, 0, 1)",
                [],
            )
            .unwrap();

        migrate(&mut connection, &MIGRATIONS[..2]).unwrap();

        assert_eq!(version(&connection), 2);
        assert_eq!(
            columns(&connection, "conversations"),
            [
                "id",
                "title",
                "created_at",
                "updated_at",
                "last_model_name",
                "system_prompt"
            ]
        );
        let kept: String = connection
            .query_row("SELECT id FROM conversations", [], |row| row.get(0))
            .unwrap();
        assert_eq!(kept, "saved mid-reply");
    }

    #[test]
    fn migration_3_adds_the_models_table_and_keeps_the_conversations() {
        let mut connection = Connection::open_in_memory().unwrap();
        migrate(&mut connection, &MIGRATIONS[..2]).unwrap();
        connection
            .execute(
                "INSERT INTO conversations (id, created_at, updated_at) VALUES ('kept', 0, 0)",
                [],
            )
            .unwrap();

        migrate(&mut connection, &MIGRATIONS[..3]).unwrap();

        assert_eq!(version(&connection), 3);
        assert_eq!(
            columns(&connection, "models"),
            [
                "id",
                "path",
                "size_bytes",
                "added_at",
                "missing",
                "source_repository",
                "file_name",
                "sha256",
                "licence"
            ]
        );
        let kept: String = connection
            .query_row("SELECT id FROM conversations", [], |row| row.get(0))
            .unwrap();
        assert_eq!(kept, "kept");
    }

    #[test]
    fn migration_4_adds_the_downloads_table_and_keeps_the_models() {
        let mut connection = Connection::open_in_memory().unwrap();
        migrate(&mut connection, &MIGRATIONS[..3]).unwrap();
        connection
            .execute(
                "INSERT INTO models (path, size_bytes, added_at, missing) \
                 VALUES ('/kept.gguf', 8, 0, 0)",
                [],
            )
            .unwrap();

        migrate(&mut connection, &MIGRATIONS[..4]).unwrap();

        assert_eq!(version(&connection), 4);
        assert_eq!(
            columns(&connection, "downloads"),
            [
                "id",
                "repository",
                "file_name",
                "size_bytes",
                "sha256",
                "licence"
            ]
        );
        let kept: String = connection
            .query_row("SELECT path FROM models", [], |row| row.get(0))
            .unwrap();
        assert_eq!(kept, "/kept.gguf");
    }

    /// Every row of `query`, each as its columns in text.
    fn rows(connection: &Connection, query: &str) -> Vec<Vec<Option<String>>> {
        let mut statement = connection.prepare(query).unwrap();
        let count = statement.column_count();
        statement
            .query_map([], |row| {
                (0..count)
                    .map(|index| row.get::<_, rusqlite::types::Value>(index))
                    .map(|value| {
                        value.map(|value| match value {
                            rusqlite::types::Value::Null => None,
                            rusqlite::types::Value::Integer(number) => Some(number.to_string()),
                            rusqlite::types::Value::Text(text) => Some(text),
                            other => Some(format!("{other:?}")),
                        })
                    })
                    .collect()
            })
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap()
    }

    fn text(values: &[Option<&str>]) -> Vec<Option<String>> {
        values
            .iter()
            .map(|value| value.map(str::to_owned))
            .collect()
    }

    #[test]
    fn migration_5_moves_each_model_s_file_to_a_table_of_files_in_gguf_format() {
        let mut connection = Connection::open_in_memory().unwrap();
        migrate(&mut connection, &MIGRATIONS[..4]).unwrap();
        connection
            .execute_batch(&format!(
                "INSERT INTO models (id, path, size_bytes, added_at, missing) \
                     VALUES (3, '/home/me/imported.gguf', 8, 10, 0); \
                 INSERT INTO models (id, path, size_bytes, added_at, missing, \
                         source_repository, file_name, sha256, licence) \
                     VALUES (7, '/models/qwen.gguf', 64, 20, 1, \
                         'Qwen/Qwen2.5-0.5B-Instruct-GGUF', 'qwen.gguf', '{}', 'apache-2.0');",
                "ab".repeat(32)
            ))
            .unwrap();

        migrate(&mut connection, &MIGRATIONS[..5]).unwrap();

        assert_eq!(
            columns(&connection, "models"),
            [
                "id",
                "path",
                "format",
                "size_bytes",
                "added_at",
                "missing",
                "source_repository",
                "licence"
            ]
        );
        assert_eq!(
            rows(&connection, "SELECT * FROM models ORDER BY id"),
            [
                text(&[
                    Some("3"),
                    Some("/home/me/imported.gguf"),
                    Some("gguf"),
                    Some("8"),
                    Some("10"),
                    Some("0"),
                    None,
                    None
                ]),
                text(&[
                    Some("7"),
                    Some("/models/qwen.gguf"),
                    Some("gguf"),
                    Some("64"),
                    Some("20"),
                    Some("1"),
                    Some("Qwen/Qwen2.5-0.5B-Instruct-GGUF"),
                    Some("apache-2.0")
                ]),
            ]
        );
        assert_eq!(
            rows(&connection, "SELECT * FROM model_files"),
            [text(&[
                Some("7"),
                Some("0"),
                Some("qwen.gguf"),
                Some("64"),
                Some(&"ab".repeat(32)),
                None
            ])]
        );
    }

    #[test]
    fn migration_5_moves_each_download_s_file_to_a_table_of_files_in_gguf_format() {
        let mut connection = Connection::open_in_memory().unwrap();
        migrate(&mut connection, &MIGRATIONS[..4]).unwrap();
        connection
            .execute(
                "INSERT INTO downloads (id, repository, file_name, size_bytes, sha256, licence) \
                 VALUES (4, 'Qwen/Qwen2.5-0.5B-Instruct-GGUF', 'qwen.gguf', 64, ?1, NULL)",
                ["cd".repeat(32)],
            )
            .unwrap();

        migrate(&mut connection, MIGRATIONS).unwrap();

        assert_eq!(
            rows(&connection, "SELECT * FROM downloads"),
            [text(&[
                Some("4"),
                Some("Qwen/Qwen2.5-0.5B-Instruct-GGUF"),
                Some("gguf"),
                None
            ])]
        );
        assert_eq!(
            rows(&connection, "SELECT * FROM download_files"),
            [text(&[
                Some("4"),
                Some("0"),
                Some("qwen.gguf"),
                Some("64"),
                Some(&"cd".repeat(32)),
                None
            ])]
        );
    }

    #[test]
    fn after_migration_5_a_model_s_files_go_with_it() {
        let mut connection = Connection::open_in_memory().unwrap();
        connection
            .pragma_update(None, "foreign_keys", true)
            .unwrap();
        migrate(&mut connection, MIGRATIONS).unwrap();
        connection
            .execute_batch(&format!(
                "INSERT INTO models (id, path, format, size_bytes, added_at, missing, \
                         source_repository) \
                     VALUES (1, '/models/qwen', 'safetensors', 9, 0, 0, 'Qwen/Qwen2.5'); \
                 INSERT INTO model_files VALUES (1, 0, 'model.safetensors', 8, '{}', NULL); \
                 INSERT INTO model_files VALUES (1, 1, 'config.json', 1, NULL, '{}'); \
                 DELETE FROM models;",
                "ab".repeat(32),
                "cd".repeat(20)
            ))
            .unwrap();

        assert!(rows(&connection, "SELECT * FROM model_files").is_empty());
    }

    #[test]
    fn after_migration_5_a_file_has_exactly_one_checksum() {
        let mut connection = Connection::open_in_memory().unwrap();
        migrate(&mut connection, MIGRATIONS).unwrap();
        connection
            .execute(
                "INSERT INTO models (id, path, format, size_bytes, added_at, missing) \
                 VALUES (1, '/models/qwen', 'safetensors', 9, 0, 0)",
                [],
            )
            .unwrap();

        let neither = connection.execute(
            "INSERT INTO model_files VALUES (1, 0, 'a', 1, NULL, NULL)",
            [],
        );
        let both = connection.execute(
            "INSERT INTO model_files VALUES (1, 0, 'a', 1, ?1, ?2)",
            ["ab".repeat(32), "cd".repeat(20)],
        );

        assert!(neither.is_err());
        assert!(both.is_err());
    }

    /// A database at version 5 holding one conversation with `messages`:
    /// each its role, its text, and whether it was interrupted.
    fn with_messages(messages: &[(&str, &str, bool)]) -> Connection {
        let mut connection = Connection::open_in_memory().unwrap();
        migrate(&mut connection, &MIGRATIONS[..5]).unwrap();
        connection
            .execute(
                "INSERT INTO conversations (id, created_at, updated_at) VALUES ('kept', 0, 0)",
                [],
            )
            .unwrap();
        for (position, (role, text, interrupted)) in (0_i64..).zip(messages) {
            connection
                .execute(
                    "INSERT INTO messages VALUES ('kept', ?1, ?2, ?3, ?4)",
                    rusqlite::params![position, role, text, interrupted],
                )
                .unwrap();
        }
        connection
    }

    /// The messages after migration 6: role, text, reasoning, interruption
    /// and its limit.
    fn migrated_messages(messages: &[(&str, &str, bool)]) -> Vec<Vec<Option<String>>> {
        let mut connection = with_messages(messages);
        migrate(&mut connection, &MIGRATIONS[..6]).unwrap();
        rows(
            &connection,
            "SELECT role, text, reasoning, interruption, limit_tokens FROM messages \
             ORDER BY position",
        )
    }

    #[test]
    fn migration_6_keeps_the_messages_and_says_the_interrupted_ones_were_stopped() {
        assert_eq!(
            migrated_messages(&[
                ("user", "Hello", false),
                ("assistant", "Hi!", false),
                ("user", "A story", false),
                ("assistant", "Once", true),
            ]),
            [
                text(&[Some("user"), Some("Hello"), None, None, None]),
                text(&[Some("assistant"), Some("Hi!"), None, None, None]),
                text(&[Some("user"), Some("A story"), None, None, None]),
                text(&[Some("assistant"), Some("Once"), None, Some("stopped"), None]),
            ]
        );
    }

    #[test]
    fn migration_6_takes_the_reasoning_out_of_the_replies_kept_with_it() {
        assert_eq!(
            migrated_messages(&[
                (
                    "assistant",
                    "<think>\nEasy.\n\nVery.\n</think>\n\nParis.\n",
                    false
                ),
                ("assistant", "\n<think>\nEasy.\n</think>\n\nPar", true),
                // Told not to think, a model wrote the tags all the same.
                ("assistant", "<think>\n\n</think>\n\nParis.", false),
            ]),
            [
                text(&[
                    Some("assistant"),
                    Some("Paris.\n"),
                    Some("Easy.\n\nVery."),
                    None,
                    None
                ]),
                text(&[
                    Some("assistant"),
                    Some("Par"),
                    Some("Easy."),
                    Some("stopped"),
                    None
                ]),
                text(&[Some("assistant"), Some("Paris."), None, None, None]),
            ]
        );
    }

    #[test]
    fn migration_6_says_a_reply_without_an_answer_was_cut() {
        // A limit had cut the second one, which was recorded as complete.
        assert_eq!(
            migrated_messages(&[
                ("assistant", "<think>\nThe user", true),
                ("assistant", "<think>\nThe user", false),
                ("assistant", "<think>\nThe user\n</think>\n\n", false),
            ]),
            vec![
                text(&[
                    Some("assistant"),
                    Some(""),
                    Some("The user"),
                    Some("stopped"),
                    None
                ]);
                3
            ]
        );
    }

    #[test]
    fn migration_6_leaves_the_tags_that_are_no_reasoning() {
        let untouched = [
            // The user's own text is never cut.
            ("user", "<think>\nWhat is this tag?", false),
            ("assistant", "Models write <think> and </think>.", false),
            // Taken out, nothing would be left of the message.
            ("assistant", "<think>\n\n</think>", false),
        ];

        let migrated = migrated_messages(&untouched);

        for (row, (role, kept, _)) in migrated.iter().zip(untouched) {
            assert_eq!(*row, text(&[Some(role), Some(kept), None, None, None]));
        }
    }

    #[test]
    fn migration_6_lets_the_model_think_in_every_conversation_kept() {
        let mut connection = with_messages(&[]);

        migrate(&mut connection, &MIGRATIONS[..6]).unwrap();

        assert_eq!(
            rows(&connection, "SELECT id, thinking FROM conversations"),
            [text(&[Some("kept"), Some("1")])]
        );
    }

    #[test]
    fn after_migration_6_only_a_limit_has_a_size() {
        let mut connection = with_messages(&[]);
        migrate(&mut connection, &MIGRATIONS[..6]).unwrap();
        let mut position = 0;
        let mut insert = |interruption: Option<&str>, limit: Option<i64>| {
            position += 1;
            connection.execute(
                "INSERT INTO messages \
                     (conversation_id, position, role, text, interruption, limit_tokens) \
                 VALUES ('kept', ?1, 'assistant', 'Once', ?2, ?3)",
                rusqlite::params![position, interruption, limit],
            )
        };

        assert!(insert(None, None).is_ok());
        assert!(insert(Some("stopped"), None).is_ok());
        assert!(insert(Some("max_tokens"), Some(2_048)).is_ok());
        assert!(insert(Some("full_context"), Some(4_096)).is_ok());
        for (interruption, limit) in [
            (None, Some(1)),
            (Some("stopped"), Some(1)),
            (Some("max_tokens"), None),
            (Some("full_context"), None),
            (Some("tired"), None),
        ] {
            assert!(
                insert(interruption, limit).is_err(),
                "{interruption:?} {limit:?}"
            );
        }
    }

    #[test]
    fn migration_7_has_the_model_think_a_little_in_every_conversation_kept() {
        let mut connection = with_messages(&[]);

        migrate(&mut connection, &MIGRATIONS[..7]).unwrap();

        assert_eq!(
            rows(
                &connection,
                "SELECT id, reasoning_effort, reasoning_limit FROM conversations"
            ),
            [text(&[Some("kept"), Some("low"), Some("medium")])]
        );
        for column in ["reasoning_effort", "reasoning_limit"] {
            let unknown = format!("UPDATE conversations SET {column} = 'endless'");
            assert!(connection.execute(&unknown, []).is_err(), "{column}");
        }
    }

    #[test]
    fn migrating_twice_is_harmless() {
        let mut connection = Connection::open_in_memory().unwrap();
        migrate(&mut connection, MIGRATIONS).unwrap();
        connection
            .execute(
                "INSERT INTO conversations (id, created_at, updated_at) \
                 VALUES ('kept', 0, 0)",
                [],
            )
            .unwrap();

        let second_run = migrate(&mut connection, MIGRATIONS);

        assert!(second_run.is_ok(), "{second_run:?}");
        assert_eq!(version(&connection), 7);
        let count: i64 = connection
            .query_row("SELECT COUNT(*) FROM conversations", [], |row| row.get(0))
            .unwrap();
        assert_eq!(count, 1);
    }

    #[test]
    fn only_the_migrations_not_applied_yet_run() {
        let mut connection = Connection::open_in_memory().unwrap();
        migrate(&mut connection, &["CREATE TABLE first (x);"]).unwrap();

        // Running the first script again would fail: its table exists.
        let outcome = migrate(
            &mut connection,
            &["CREATE TABLE first (x);", "CREATE TABLE second (x);"],
        );

        assert!(outcome.is_ok(), "{outcome:?}");
        assert_eq!(version(&connection), 2);
        assert_eq!(tables(&connection), ["first", "second"]);
    }

    #[test]
    fn a_failing_migration_leaves_the_database_as_it_was() {
        let mut connection = Connection::open_in_memory().unwrap();

        let outcome = migrate(
            &mut connection,
            &["CREATE TABLE first (x);", "CREATE TABLE broken ("],
        );

        assert!(
            matches!(outcome, Err(StoreError::Database(_))),
            "{outcome:?}"
        );
        assert_eq!(version(&connection), 0);
        assert!(tables(&connection).is_empty());
    }

    #[test]
    fn a_database_newer_than_the_app_is_refused_and_left_as_it_is() {
        let mut connection = Connection::open_in_memory().unwrap();
        migrate(
            &mut connection,
            &["CREATE TABLE first (x);", "CREATE TABLE second (x);"],
        )
        .unwrap();

        let outcome = migrate(&mut connection, &["CREATE TABLE first (x);"]);

        assert!(
            matches!(
                outcome,
                Err(StoreError::NewerSchema {
                    found: 2,
                    latest: 1
                })
            ),
            "{outcome:?}"
        );
        assert_eq!(version(&connection), 2);
    }
}
