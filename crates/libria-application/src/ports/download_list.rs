use libria_domain::RemotePackage;

/// The port through which the application keeps the downloads the user
/// asked for and that have not ended, from one run of the app to the
/// next, so that closing the app does not lose them. Every call blocks
/// until it is done.
///
/// Only what the user asked is kept, in order: the model's files and the
/// licence they accepted. How far each download went is what its files on
/// disk say, and where it stood (queued, paused...) is not kept: every
/// download comes back paused.
pub trait DownloadList {
    /// The downloads kept, in the order they were given to
    /// [`Self::replace`] last; none when nothing was ever kept.
    fn load(&self) -> Result<Vec<SavedDownload>, DownloadListError>;

    /// Keeps `downloads`, in this order, in place of every download kept
    /// before.
    fn replace(&mut self, downloads: &[SavedDownload]) -> Result<(), DownloadListError>;
}

/// A download the user asked for: the model's files, and the licence of
/// its repository, which they accepted before it started.
///
/// The fields are public because it is plain data: each one checks its
/// own rules.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SavedDownload {
    /// The model to download, as the catalogue described its files.
    pub package: RemotePackage,
    /// The licence its repository declared, as the user accepted it, or
    /// `None` when it declared none.
    pub licence: Option<String>,
}

/// Why the list of downloads could not be read or written. Adapters
/// translate their library's errors into these variants.
///
/// The `#[error]` texts are for logs and developers only.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum DownloadListError {
    /// The list could not be read or written. The text comes from the
    /// underlying library and is meant for logs, never shown as is.
    #[error("storage failure: {0}")]
    Storage(String),
}
