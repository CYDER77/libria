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

        assert_eq!(version(&connection), 4);
        assert_eq!(
            tables(&connection),
            ["conversations", "downloads", "messages", "models"]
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

        migrate(&mut connection, MIGRATIONS).unwrap();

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
        assert_eq!(version(&connection), 4);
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
