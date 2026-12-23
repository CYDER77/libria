//! The `ConversationRepository`, `ModelLibrary` and `DownloadList`
//! contracts, run against
//! the SQLite store on a temporary file: the very rules the in-memory fakes
//! follow, so the two cannot drift apart.

// Clippy treats only `#[test]` functions as test code, not the helper
// below; but this whole file is tests, where failing loudly is the point.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::fs;
use std::path::{Path, PathBuf};

use libria_application::contract::model_library::LibraryDisk;
use libria_application::ports::{
    ConversationRepository, ConversationSummary, DownloadList, DownloadListError, LibraryError,
    ModelLibrary, RepositoryError, SavedDownload,
};
use libria_domain::{
    Conversation, ConversationId, EngineAbilities, HeaderFacts, LocalModel, Timestamp,
};
use libria_gguf::test_support::GgufBytes;
use libria_store::{SqliteConversationRepository, SqliteDownloadList, SqliteModelLibrary};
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

/// A library whose database file lives in a temporary folder of its own,
/// beside the folder its files are written to, both removed when the
/// library is dropped.
struct TemporaryLibrary {
    library: SqliteModelLibrary,
    // Dropped after the library, as for `TemporaryStore`.
    folder: TempDir,
}

impl TemporaryLibrary {
    fn new() -> Self {
        let folder = TempDir::new().unwrap();
        let library = SqliteModelLibrary::open(&folder.path().join("libria.db")).unwrap();
        Self { library, folder }
    }
}

impl ModelLibrary for TemporaryLibrary {
    fn list(&self) -> Result<Vec<LocalModel>, LibraryError> {
        self.library.list()
    }

    fn add(&mut self, model: &LocalModel) -> Result<(), LibraryError> {
        self.library.add(model)
    }

    fn remove(&mut self, path: &Path) -> Result<(), LibraryError> {
        self.library.remove(path)
    }

    fn import(
        &mut self,
        path: &Path,
        added_at: Timestamp,
        gguf_engine: &EngineAbilities,
    ) -> Result<LocalModel, LibraryError> {
        self.library.import(path, added_at, gguf_engine)
    }

    fn reconcile(&mut self) -> Result<(), LibraryError> {
        self.library.reconcile()
    }
}

impl LibraryDisk for TemporaryLibrary {
    fn write_file(&mut self, name: &str, content: &[u8]) -> PathBuf {
        let path = self.folder.path().join("disk").join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, content).unwrap();
        path
    }

    fn write_gguf_file(&mut self, name: &str, header: &HeaderFacts, size: usize) -> PathBuf {
        let mut content = GgufBytes::saying(header).build_file();
        assert!(content.len() <= size, "the header takes {}", content.len());
        content.resize(size, 0);
        self.write_file(name, &content)
    }

    fn delete_file(&mut self, path: &Path) {
        fs::remove_file(path).unwrap();
    }

    fn delete_folder(&mut self, path: &Path) {
        fs::remove_dir_all(path).unwrap();
    }

    fn file_exists(&self, path: &Path) -> bool {
        path.is_file()
    }

    fn folder_exists(&self, path: &Path) -> bool {
        path.is_dir()
    }
}

mod model_library {
    libria_application::model_library_contract!(super::TemporaryLibrary::new);
}

/// A list of downloads whose database file lives in a temporary folder of
/// its own, removed when the list is dropped.
struct TemporaryDownloadList {
    list: SqliteDownloadList,
    // Dropped after the list, as for `TemporaryStore`.
    _folder: TempDir,
}

impl TemporaryDownloadList {
    fn new() -> Self {
        let folder = TempDir::new().unwrap();
        let list = SqliteDownloadList::open(&folder.path().join("libria.db")).unwrap();
        Self {
            list,
            _folder: folder,
        }
    }
}

impl DownloadList for TemporaryDownloadList {
    fn load(&self) -> Result<Vec<SavedDownload>, DownloadListError> {
        self.list.load()
    }

    fn replace(&mut self, downloads: &[SavedDownload]) -> Result<(), DownloadListError> {
        self.list.replace(downloads)
    }
}

mod download_list {
    libria_application::download_list_contract!(super::TemporaryDownloadList::new);
}
