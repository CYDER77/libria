//! What the app prepares before its window opens, and why starting can
//! fail.

use std::path::{Path, PathBuf};
use std::{fs, io};

use libria_application::ports::RepositoryError;
use libria_store::SqliteConversationRepository;

/// The name of the conversation database, in the app's data folder.
const DATABASE_FILE: &str = "libria.db";

/// Why the app could not start. [`crate::run`] writes it to the log.
#[derive(Debug, thiserror::Error)]
pub enum StartupError {
    /// Tauri could not build the app, or find the user's data folder.
    #[error(transparent)]
    Tauri(#[from] tauri::Error),
    /// The app's data folder did not exist and could not be made.
    #[error("could not make the data folder {}: {source}", path.display())]
    DataFolder {
        /// The folder the app tried to make.
        path: PathBuf,
        /// What the operating system answered.
        source: io::Error,
    },
    /// The conversation database could not be opened: damaged, made by a
    /// newer version of the app, or not readable.
    #[error("could not open the conversation database {}: {source}", path.display())]
    Database {
        /// The database file.
        path: PathBuf,
        /// What the store answered.
        source: RepositoryError,
    },
    /// The operating system could not start one of the worker's threads.
    #[error("could not start a worker thread: {0}")]
    Worker(io::Error),
}

/// Opens the conversation database in `data_folder`, making the folder
/// first when it does not exist yet, as on the app's first start.
pub(crate) fn open_conversations(
    data_folder: &Path,
) -> Result<SqliteConversationRepository, StartupError> {
    fs::create_dir_all(data_folder).map_err(|source| StartupError::DataFolder {
        path: data_folder.to_owned(),
        source,
    })?;
    let path = data_folder.join(DATABASE_FILE);
    SqliteConversationRepository::open(&path)
        .map_err(|source| StartupError::Database { path, source })
}

#[cfg(test)]
mod tests {
    use std::fs;

    use libria_application::ports::ConversationRepository;
    use libria_domain::{Conversation, ConversationId, Timestamp};
    use tempfile::TempDir;
    use uuid::Uuid;

    use super::*;

    #[test]
    fn the_database_is_opened_in_the_data_folder_made_when_missing() {
        let root = TempDir::new().unwrap();
        let data_folder = root.path().join("data").join("org.libria.desktop");
        let conversation = Conversation::new(
            ConversationId::from_uuid(Uuid::from_u128(1)),
            Timestamp::from_unix_millis(0),
        );

        let mut store = open_conversations(&data_folder).unwrap();
        store.save(&conversation).unwrap();

        assert!(data_folder.join("libria.db").is_file());
        drop(store);
        let reopened = open_conversations(&data_folder).unwrap();
        assert_eq!(reopened.load(conversation.id()), Ok(conversation));
    }

    #[test]
    fn a_data_folder_that_cannot_be_made_is_a_startup_error() {
        let root = TempDir::new().unwrap();
        let file = root.path().join("a file");
        fs::write(&file, "not a folder").unwrap();

        let outcome = open_conversations(&file.join("data"));

        assert!(
            matches!(outcome, Err(StartupError::DataFolder { .. })),
            "{outcome:?}"
        );
    }

    #[test]
    fn a_database_that_cannot_be_opened_is_a_startup_error() {
        let root = TempDir::new().unwrap();
        fs::write(
            root.path().join("libria.db"),
            "This is not a SQLite database at all.",
        )
        .unwrap();

        let outcome = open_conversations(root.path());

        assert!(
            matches!(outcome, Err(StartupError::Database { .. })),
            "{outcome:?}"
        );
    }
}
