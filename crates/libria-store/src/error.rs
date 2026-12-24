use std::io;
use std::path::PathBuf;

use libria_application::ports::{DownloadListError, LibraryError, RepositoryError};
use libria_domain::DomainError;

/// What can go wrong inside the store. It never leaves the crate: the
/// store reports it through the ports as a [`RepositoryError`], a
/// [`LibraryError`] or a [`DownloadListError`], so no rusqlite type
/// reaches the application.
#[derive(Debug, thiserror::Error)]
pub(crate) enum StoreError {
    /// SQLite could not open the file, or failed or refused a statement.
    #[error("database error: {0}")]
    Database(#[from] rusqlite::Error),
    /// The file was written by a newer version of the app, whose schema
    /// this one does not know; changing it could lose that version's data.
    #[error("the database schema is at version {found}, newer than this app's {latest}")]
    NewerSchema {
        /// The schema version found in the file.
        found: i64,
        /// The latest version this app knows.
        latest: i64,
    },
    /// A stored conversation, model or download breaks a domain rule: the file was
    /// damaged or edited by another program.
    #[error("stored data breaks a rule: {0}")]
    BrokenRule(#[from] DomainError),
    /// A stored conversation id is not a UUID.
    #[error("a stored conversation id is not a UUID: {0}")]
    InvalidId(#[from] uuid::Error),
    /// A stored message has a role this app does not know.
    #[error("a stored message has an unknown role: {0:?}")]
    UnknownRole(String),
    /// A stored reply was cut for a reason this app does not know, or by a
    /// limit without its size.
    #[error("a stored reply has an unknown interruption: {0:?}")]
    UnknownInterruption(String),
    /// A stored conversation asks for a way of thinking this app does not
    /// know.
    #[error("a stored conversation has an unknown way of thinking: {0:?}")]
    UnknownThinking(String),
    /// A stored model or download has a format this app does not know.
    #[error("a stored model has an unknown format: {0:?}")]
    UnknownFormat(String),
    /// A model's path is not valid UTF-8, and paths are stored as text.
    #[error("the path {} is not valid UTF-8", .0.display())]
    PathNotUtf8(PathBuf),
    /// A model's file, or its folder, could not be deleted.
    #[error("could not delete the model file {}: {source}", path.display())]
    Delete {
        /// The file the library tried to delete.
        path: PathBuf,
        /// What the operating system answered.
        source: io::Error,
    },
}

impl From<StoreError> for RepositoryError {
    fn from(error: StoreError) -> Self {
        Self::StorageFailure(error.to_string())
    }
}

impl From<StoreError> for LibraryError {
    fn from(error: StoreError) -> Self {
        Self::Storage(error.to_string())
    }
}

impl From<StoreError> for DownloadListError {
    fn from(error: StoreError) -> Self {
        Self::Storage(error.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_store_error_reaches_the_port_as_a_storage_failure_with_its_details() {
        let error = StoreError::UnknownRole("narrator".to_owned());

        assert_eq!(
            RepositoryError::from(error),
            RepositoryError::StorageFailure(
                "a stored message has an unknown role: \"narrator\"".to_owned()
            )
        );
    }

    #[test]
    fn a_store_error_reaches_the_library_port_as_a_storage_failure_with_its_details() {
        let error = StoreError::PathNotUtf8(PathBuf::from("/models/model.gguf"));

        assert_eq!(
            LibraryError::from(error),
            LibraryError::Storage("the path /models/model.gguf is not valid UTF-8".to_owned())
        );
    }
}
