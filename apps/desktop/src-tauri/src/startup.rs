//! What the app prepares before its window opens, and why starting can
//! fail.

use std::path::{Path, PathBuf};
use std::{fs, io};

use libria_application::ports::RepositoryError;
use libria_store::SqliteConversationRepository;

use crate::StartupProblemView;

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

/// What the page learns about the start-up (`startup_problem` command):
/// why the app opened without its conversations, or `None` when it has
/// them.
pub(crate) struct StartupReport(pub(crate) Option<StartupProblemView>);

impl StartupError {
    /// What the window says when the app opens without its conversations,
    /// for the failures the user can do something about: a data folder
    /// that cannot be made, a database that cannot be opened. `None` for
    /// the others, which leave no window to show.
    pub(crate) fn problem(&self) -> Option<StartupProblemView> {
        match self {
            Self::DataFolder { path, .. } => Some(StartupProblemView::DataFolder {
                path: path.display().to_string(),
            }),
            Self::Database { path, .. } => Some(StartupProblemView::Database {
                path: path.display().to_string(),
            }),
            Self::Tauri(_) | Self::Worker(_) => None,
        }
    }
}

/// The name of the conversation database in the app's data folder.
/// Development builds (`just dev`) keep their own, so that what is tried
/// there, a newer schema included, never reaches the conversations of the
/// built app.
fn database_file(development: bool) -> &'static str {
    if development {
        "libria-dev.db"
    } else {
        "libria.db"
    }
}

/// Opens the conversation database in `data_folder`, making the folder
/// first when it does not exist yet, as on the app's first start. Debug
/// builds open a database of their own (see [`database_file`]).
pub(crate) fn open_conversations(
    data_folder: &Path,
) -> Result<SqliteConversationRepository, StartupError> {
    fs::create_dir_all(data_folder).map_err(|source| StartupError::DataFolder {
        path: data_folder.to_owned(),
        source,
    })?;
    let path = data_folder.join(database_file(cfg!(debug_assertions)));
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
    use crate::StartupProblemView;

    #[test]
    fn development_builds_keep_a_database_of_their_own() {
        assert_eq!(database_file(false), "libria.db");
        assert_eq!(database_file(true), "libria-dev.db");
    }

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

        // Tests are debug builds.
        assert!(data_folder.join("libria-dev.db").is_file());
        drop(store);
        let reopened = open_conversations(&data_folder).unwrap();
        assert_eq!(reopened.load(conversation.id()), Ok(conversation));
    }

    #[test]
    fn a_data_folder_left_by_version_0_1_0_gets_its_database_beside_the_webview_files() {
        // Version 0.1.0 kept no conversation, but its window's webview left
        // its own files in the data folder.
        let data_folder = TempDir::new().unwrap();
        fs::create_dir(data_folder.path().join("localstorage")).unwrap();
        fs::write(data_folder.path().join("hsts-storage.sqlite"), "").unwrap();

        let store = open_conversations(data_folder.path()).unwrap();

        assert_eq!(store.list_summaries(), Ok(vec![]));
        assert!(data_folder.path().join("localstorage").is_dir());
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
            root.path().join(database_file(cfg!(debug_assertions))),
            "This is not a SQLite database at all.",
        )
        .unwrap();

        let outcome = open_conversations(root.path());

        assert!(
            matches!(outcome, Err(StartupError::Database { .. })),
            "{outcome:?}"
        );
    }

    #[test]
    fn conversations_that_cannot_be_opened_are_a_problem_the_window_shows() {
        let folder = PathBuf::from("/data/org.libria.desktop");
        let database = folder.join("libria.db");
        let no_folder = StartupError::DataFolder {
            path: folder.clone(),
            source: io::Error::from(io::ErrorKind::PermissionDenied),
        };
        let no_database = StartupError::Database {
            path: database.clone(),
            source: RepositoryError::StorageFailure("file is not a database".to_owned()),
        };

        assert_eq!(
            no_folder.problem(),
            Some(StartupProblemView::DataFolder {
                path: folder.display().to_string()
            })
        );
        assert_eq!(
            no_database.problem(),
            Some(StartupProblemView::Database {
                path: database.display().to_string()
            })
        );
    }

    #[test]
    fn a_worker_that_cannot_start_is_no_problem_for_the_window_to_show() {
        let error = StartupError::Worker(io::Error::from(io::ErrorKind::OutOfMemory));

        assert_eq!(error.problem(), None);
    }
}
