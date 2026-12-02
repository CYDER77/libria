//! Opening the database file, shared by the conversation repository and
//! the model library: both keep their tables in the same file.

use std::path::Path;

use rusqlite::Connection;

use crate::error::StoreError;
use crate::schema;

/// Opens the database file at `path`, creating it when missing, turns on
/// what each connection needs, and brings the schema up to date.
pub(crate) fn open(path: &Path) -> Result<Connection, StoreError> {
    let mut connection = Connection::open(path)?;
    // SQLite leaves foreign keys off unless each connection turns them
    // on; without them, deleting a conversation would keep its messages.
    connection.pragma_update(None, "foreign_keys", true)?;
    // Write-ahead logging: commits are faster, and readers no longer
    // wait for a writer. The file keeps the mode once set. Where the
    // file system cannot do it (some network drives), SQLite stays in
    // its default mode, which works too, so the outcome is not checked.
    connection.pragma_update_and_check(None, "journal_mode", "wal", |_| Ok(()))?;
    schema::migrate(&mut connection, schema::MIGRATIONS)?;
    Ok(connection)
}
