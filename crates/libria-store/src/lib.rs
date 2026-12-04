//! LibrIA storage on SQLite: the adapters that implement the application's
//! `ConversationRepository`, `ModelLibrary` and `DownloadList` ports, so
//! conversations, the list of model files and the downloads not finished
//! outlive the app.
//!
//! The database is one file, whose path the caller chooses; the three
//! adapters keep their tables in it. Opening it applies the schema migrations it
//! lacks. No rusqlite type leaves this crate: every failure is reported as
//! the port's error.

mod database;
mod downloads;
mod error;
mod files;
mod library;
mod repository;
mod schema;

pub use downloads::SqliteDownloadList;
pub use library::SqliteModelLibrary;
pub use repository::SqliteConversationRepository;
