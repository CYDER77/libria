//! LibrIA conversation storage on SQLite: the adapter that implements the
//! application's `ConversationRepository` port, so conversations outlive
//! the app.
//!
//! The database is one file, whose path the caller chooses. Opening it
//! applies the schema migrations it lacks. No rusqlite type leaves this
//! crate: every failure is reported as a `RepositoryError`.

mod error;
mod repository;
mod schema;

pub use repository::SqliteConversationRepository;
