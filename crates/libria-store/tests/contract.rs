//! The `ConversationRepository` contract, run against the SQLite store on
//! a temporary file: the very rules the in-memory fake follows, so the two
//! cannot drift apart.

// Clippy treats only `#[test]` functions as test code, not the helper
// below; but this whole file is tests, where failing loudly is the point.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use libria_application::ports::{ConversationRepository, ConversationSummary, RepositoryError};
use libria_domain::{Conversation, ConversationId};
use libria_store::SqliteConversationRepository;
use tempfile::TempDir;

/// A store whose database file lives in a temporary folder of its own,
/// removed when the store is dropped.
struct TemporaryStore {
    store: SqliteConversationRepository,
    // Fields are dropped in order: the database closes before its folder
    // is removed.
    _folder: TempDir,
}

impl TemporaryStore {
    fn new() -> Self {
        let folder = TempDir::new().unwrap();
        let store = SqliteConversationRepository::open(&folder.path().join("libria.db")).unwrap();
        Self {
            store,
            _folder: folder,
        }
    }
}

impl ConversationRepository for TemporaryStore {
    fn save(&mut self, conversation: &Conversation) -> Result<(), RepositoryError> {
        self.store.save(conversation)
    }

    fn load(&self, id: ConversationId) -> Result<Conversation, RepositoryError> {
        self.store.load(id)
    }

    fn list_summaries(&self) -> Result<Vec<ConversationSummary>, RepositoryError> {
        self.store.list_summaries()
    }

    fn delete(&mut self, id: ConversationId) -> Result<(), RepositoryError> {
        self.store.delete(id)
    }
}

libria_application::conversation_repository_contract!(TemporaryStore::new);
