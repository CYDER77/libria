//! LibrIA storage on SQLite: the adapters that implement the application's
//! `ConversationRepository` and `ModelLibrary` ports, so conversations and
//! the list of model files outlive the app.
//!
//! The database is one file, whose path the caller chooses; both adapters
//! keep their tables in it. Opening it applies the schema migrations it
//! lacks. No rusqlite type leaves this crate: every failure is reported as
//! the port's error.

mod database;
mod error;
mod library;
mod repository;
mod schema;

pub use library::SqliteModelLibrary;
pub use repository::SqliteConversationRepository;
