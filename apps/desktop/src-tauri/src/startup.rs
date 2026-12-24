//! What the app prepares before its window opens, and why starting can
//! fail.

use std::path::{Path, PathBuf};
use std::{fs, io};

use libria_application::ports::{
    Clock, DownloadList, DownloadListError, LibraryError, ModelDownloader, ModelLibrary,
    RepositoryError,
};
use libria_application::use_cases;
use libria_hub::HubError;
use libria_store::{SqliteConversationRepository, SqliteDownloadList, SqliteModelLibrary};

use crate::StartupProblemView;
use crate::system::SystemClock;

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
    /// The library of model files, kept in the same database file as the
    /// conversations, could not be opened.
    #[error("could not open the model library in {}: {source}", path.display())]
    Library {
        /// The database file.
        path: PathBuf,
        /// What the store answered.
        source: LibraryError,
    },
    /// The list of downloads, kept in the same database file as the
    /// conversations, could not be opened.
    #[error("could not open the list of downloads in {}: {source}", path.display())]
    Downloads {
        /// The database file.
        path: PathBuf,
        /// What the store answered.
        source: DownloadListError,
    },
    /// The connection to the model catalogue could not be set up: its
    /// runtime's thread could not start, or its TLS library failed.
    #[error(transparent)]
    Hub(#[from] HubError),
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
            Self::Database { path, .. }
            | Self::Library { path, .. }
            | Self::Downloads { path, .. } => Some(StartupProblemView::Database {
                path: path.display().to_string(),
            }),
            Self::Tauri(_) | Self::Hub(_) | Self::Worker(_) => None,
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

/// Where models are downloaded in `data_folder`. Development builds keep
/// their own, as they keep their own database: a model the built app
/// downloaded is in its library, and only there.
pub(crate) fn models_folder(data_folder: &Path, development: bool) -> PathBuf {
    data_folder.join(if development { "models-dev" } else { "models" })
}

/// The name of the app's entry in the system's keychain, which the user sees
/// in its manager. Development builds keep their own token, as they keep
/// their own database.
pub(crate) fn keychain_name(development: bool) -> &'static str {
    if development {
        "LibrIA (development)"
    } else {
        "LibrIA"
    }
}

/// What the app keeps in its database file: the conversations, the
/// library of model files and the downloads not ended, each through a
/// connection of its own.
#[derive(Debug)]
pub(crate) struct Storage {
    /// The conversations.
    pub(crate) conversations: SqliteConversationRepository,
    /// The library of model files.
    pub(crate) library: SqliteModelLibrary,
    /// The downloads asked for and not ended.
    pub(crate) downloads: SqliteDownloadList,
}

/// Opens the database in `data_folder`, making the folder first when it
/// does not exist yet, as on the app's first start. Debug builds open a
/// database of their own (see [`database_file`]).
pub(crate) fn open_storage(data_folder: &Path) -> Result<Storage, StartupError> {
    fs::create_dir_all(data_folder).map_err(|source| StartupError::DataFolder {
        path: data_folder.to_owned(),
        source,
    })?;
    let path = data_folder.join(database_file(cfg!(debug_assertions)));
    let conversations =
        SqliteConversationRepository::open(&path).map_err(|source| StartupError::Database {
            path: path.clone(),
            source,
        })?;
    let library = SqliteModelLibrary::open(&path).map_err(|source| StartupError::Library {
        path: path.clone(),
        source,
    })?;
    let downloads = SqliteDownloadList::open(&path)
        .map_err(|source| StartupError::Downloads { path, source })?;
    Ok(Storage {
        conversations,
        library,
        downloads,
    })
}

/// Brings the library up to date with the disk before the window opens:
/// marks the models whose file is gone, and has `downloader` delete the
/// downloads left unfinished in its folder for too long, which `list`
/// then forgets. The app works without either, so a failure is only
/// logged.
pub(crate) fn tidy_library(
    library: &mut dyn ModelLibrary,
    downloader: &mut dyn ModelDownloader,
    list: &mut dyn DownloadList,
) {
    check_library(library);
    discard_abandoned_downloads(downloader, list, &SystemClock);
}

/// Marks the models of `library` whose file is gone, and logs each one.
fn check_library(library: &mut dyn ModelLibrary) {
    match use_cases::reconcile_library(library) {
        Ok(missing) => {
            for model in missing {
                tracing::warn!(path = %model.path().display(), "a model of the library has lost its file");
            }
        }
        Err(error) => tracing::warn!("could not check the files of the model library: {error}"),
    }
}

/// Deletes the partial downloads of `downloader` that no one has written
/// to for [`use_cases::ABANDONED_AFTER`], and forgets them in `list`.
fn discard_abandoned_downloads(
    downloader: &mut dyn ModelDownloader,
    list: &mut dyn DownloadList,
    clock: &dyn Clock,
) {
    match use_cases::discard_abandoned_downloads(downloader, list, clock) {
        Ok(discarded) => {
            for path in discarded {
                tracing::info!(path = %path.display(), "deleted an abandoned partial download");
            }
        }
        Err(error) => tracing::warn!("could not delete the abandoned partial downloads: {error}"),
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use libria_application::fakes::{
        FakeClock, FakeDownloadList, FakeModelDownloader, FakeModelLibrary, gguf_abilities,
    };
    use libria_application::ports::{
        ConversationRepository, DownloadList, ModelLibrary, SavedDownload,
    };
    use libria_domain::{
        Conversation, ConversationId, LocalModel, ModelFile, ModelFormat, ModelPackage, RemoteFile,
        RemotePackage, RepositoryId, Sha256, Timestamp,
    };
    use tempfile::TempDir;
    use uuid::Uuid;

    use super::*;
    use crate::StartupProblemView;
    use crate::logging::capture::log_of;

    #[test]
    fn development_builds_keep_a_database_of_their_own() {
        assert_eq!(database_file(false), "libria.db");
        assert_eq!(database_file(true), "libria-dev.db");
    }

    #[test]
    fn development_builds_download_models_to_a_folder_of_their_own() {
        let data_folder = Path::new("/data/org.libria.desktop");

        assert_eq!(
            models_folder(data_folder, false),
            Path::new("/data/org.libria.desktop/models")
        );
        assert_eq!(
            models_folder(data_folder, true),
            Path::new("/data/org.libria.desktop/models-dev")
        );
    }

    #[test]
    fn the_database_is_opened_in_the_data_folder_made_when_missing() {
        let root = TempDir::new().unwrap();
        let data_folder = root.path().join("data").join("org.libria.desktop");
        let conversation = Conversation::new(
            ConversationId::from_uuid(Uuid::from_u128(1)),
            Timestamp::from_unix_millis(0),
        );

        let mut storage = open_storage(&data_folder).unwrap();
        storage.conversations.save(&conversation).unwrap();

        // Tests are debug builds.
        assert!(data_folder.join("libria-dev.db").is_file());
        drop(storage);
        let reopened = open_storage(&data_folder).unwrap();
        assert_eq!(
            reopened.conversations.load(conversation.id()),
            Ok(conversation)
        );
    }

    #[test]
    fn the_library_is_kept_in_the_same_database_as_the_conversations() {
        let data_folder = TempDir::new().unwrap();
        let model = LocalModel::imported(
            "/home/me/llama.gguf",
            64,
            ModelFormat::Gguf,
            Timestamp::from_unix_millis(0),
        )
        .unwrap();

        let mut storage = open_storage(data_folder.path()).unwrap();
        storage.library.add(&model).unwrap();
        drop(storage);

        let reopened = open_storage(data_folder.path()).unwrap();
        assert_eq!(reopened.library.list(), Ok(vec![model]));
        let files: Vec<_> = fs::read_dir(data_folder.path())
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .filter(|name| name.to_string_lossy().ends_with(".db"))
            .collect();
        assert_eq!(files, ["libria-dev.db"]);
    }

    /// A 4,000-byte file of the catalogue.
    fn remote_file() -> RemoteFile {
        RemoteFile {
            repository: RepositoryId::new("Qwen/Qwen2.5-0.5B-Instruct-GGUF").unwrap(),
            file: ModelFile::new(
                "qwen.gguf",
                4_000,
                Sha256::from_hex(&"ab".repeat(32)).unwrap(),
            )
            .unwrap(),
        }
    }

    fn saved() -> SavedDownload {
        let file = remote_file();
        SavedDownload {
            package: RemotePackage {
                repository: file.repository,
                package: ModelPackage::new(ModelFormat::Gguf, vec![file.file]).unwrap(),
            },
            licence: Some("apache-2.0".to_owned()),
        }
    }

    #[test]
    fn the_downloads_are_kept_in_the_same_database_as_the_conversations() {
        let data_folder = TempDir::new().unwrap();

        let mut storage = open_storage(data_folder.path()).unwrap();
        storage.downloads.replace(&[saved()]).unwrap();
        drop(storage);

        let reopened = open_storage(data_folder.path()).unwrap();
        assert_eq!(reopened.downloads.load(), Ok(vec![saved()]));
    }

    #[test]
    fn a_model_whose_file_is_gone_is_marked_missing_and_logged() {
        let mut library = FakeModelLibrary::default().with_gguf_file("/home/me/kept.gguf", 64);
        library
            .import(
                Path::new("/home/me/kept.gguf"),
                Timestamp::from_unix_millis(0),
                &gguf_abilities(),
            )
            .unwrap();
        let gone = LocalModel::imported(
            "/media/usb/gone.gguf",
            64,
            ModelFormat::Gguf,
            Timestamp::from_unix_millis(0),
        )
        .unwrap();
        library.add(&gone).unwrap();

        let log = log_of(|| check_library(&mut library));

        assert!(log.contains("/media/usb/gone.gguf"), "log: {log:?}");
        assert!(!log.contains("kept.gguf"), "log: {log:?}");
        let missing: Vec<bool> = library
            .list()
            .unwrap()
            .iter()
            .map(LocalModel::is_missing)
            .collect();
        assert_eq!(missing, [false, true]);
    }

    #[test]
    fn a_download_abandoned_for_days_is_discarded_and_forgotten() {
        let file = remote_file();
        // Written at the Unix epoch, and now is ten days later.
        let mut downloader = FakeModelDownloader::default().with_partial_file(&file, 1_000);
        let mut list = FakeDownloadList::holding(&[saved()]);
        let clock = FakeClock::at(Timestamp::from_unix_millis(10 * 24 * 60 * 60 * 1000));

        discard_abandoned_downloads(&mut downloader, &mut list, &clock);

        assert_eq!(downloader.bytes_on_disk(&file), Ok(0));
        assert_eq!(list.load(), Ok(vec![]));
    }

    #[test]
    fn a_data_folder_left_by_version_0_1_0_gets_its_database_beside_the_webview_files() {
        // Version 0.1.0 kept no conversation, but its window's webview left
        // its own files in the data folder.
        let data_folder = TempDir::new().unwrap();
        fs::create_dir(data_folder.path().join("localstorage")).unwrap();
        fs::write(data_folder.path().join("hsts-storage.sqlite"), "").unwrap();

        let storage = open_storage(data_folder.path()).unwrap();

        assert_eq!(storage.conversations.list_summaries(), Ok(vec![]));
        assert!(data_folder.path().join("localstorage").is_dir());
    }

    #[test]
    fn a_data_folder_that_cannot_be_made_is_a_startup_error() {
        let root = TempDir::new().unwrap();
        let file = root.path().join("a file");
        fs::write(&file, "not a folder").unwrap();

        let outcome = open_storage(&file.join("data"));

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

        let outcome = open_storage(root.path());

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
        let no_library = StartupError::Library {
            path: database.clone(),
            source: LibraryError::Storage("database is locked".to_owned()),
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
        assert_eq!(
            no_library.problem(),
            Some(StartupProblemView::Database {
                path: database.display().to_string()
            })
        );
    }

    #[test]
    fn a_worker_or_a_catalogue_that_cannot_start_is_no_problem_for_the_window_to_show() {
        let worker = StartupError::Worker(io::Error::from(io::ErrorKind::OutOfMemory));
        let hub = StartupError::Hub(HubError::Setup("no TLS".to_owned()));

        assert_eq!(worker.problem(), None);
        assert_eq!(hub.problem(), None);
    }
}
