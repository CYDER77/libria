use std::ops::ControlFlow;
use std::path::PathBuf;
use std::time::Duration;

use libria_domain::{Checksum, DownloadProgress, RemoteFile, Timestamp};

/// The port through which the application downloads model files from the
/// catalogue onto the user's disk, one file per call: a model of several
/// files is several calls. Every call blocks until it is done.
///
/// A download that does not finish leaves a partial file behind, which
/// the next download of the same file continues: models weigh gigabytes,
/// and a dropped connection must not cost the whole file again.
pub trait ModelDownloader {
    /// How many bytes are free on the disk where downloads are written.
    fn available_space(&self) -> Result<u64, DownloadError>;

    /// How many bytes of `file` earlier downloads left on disk: every one
    /// when a download left it complete, the bytes kept when it did not
    /// finish, 0 when there are none. A complete file counts: it is not
    /// fetched again (see [`Self::download`]).
    fn bytes_on_disk(&self, file: &RemoteFile) -> Result<u64, DownloadError>;

    /// Downloads `file`, continuing after its partial bytes if any, and
    /// hands the progress to `on_progress` as the bytes arrive (a resumed
    /// download counts the bytes kept from before).
    ///
    /// Stops as soon as `on_progress` returns `Break`, and then returns
    /// [`DownloadOutcome::Cancelled`]: being stopped is a normal end, not
    /// an error. While no byte arrives (the network is slow or silent, or
    /// the bytes kept are read back), `on_progress` is asked again now and
    /// then with the same progress, so that a pause or a cancel takes
    /// effect at once. Whether stopped or failed, what was written stays on disk
    /// as a partial file, for the next download to continue or for
    /// [`Self::discard`] to delete.
    ///
    /// Once complete, gives the file's path and the checksum of its content
    /// as written on disk, partial bytes included, of the kind the
    /// catalogue gave for the file: its SHA-256, or its Git blob id. It
    /// does not compare it with the catalogue's: the caller does.
    ///
    /// A file an earlier download left complete is not fetched again: its
    /// bytes are read back for the checksum, and reported all at once. The
    /// app may have closed after that download, before its model entered
    /// the library, or the file may be one of several that make up a
    /// model, whose download stopped on a later one.
    // `on_progress` is a trait object for the same reason as in
    // `InferenceEngine::generate`: so the trait can be used as `dyn`.
    fn download(
        &mut self,
        file: &RemoteFile,
        on_progress: &mut dyn FnMut(DownloadProgress) -> ControlFlow<()>,
    ) -> Result<DownloadOutcome, DownloadError>;

    /// Deletes whatever was downloaded of `file`, partial or complete.
    /// Nothing to delete is not an error.
    fn discard(&mut self, file: &RemoteFile) -> Result<(), DownloadError>;

    /// Deletes every partial file last written before `cutoff`, whatever
    /// file it was for, and gives their paths: downloads abandoned long
    /// enough that no one will continue them. Complete files are never
    /// touched. Nothing to delete is not an error.
    fn discard_partials_written_before(
        &mut self,
        cutoff: Timestamp,
    ) -> Result<Vec<PathBuf>, DownloadError>;
}

/// How a download that did not fail ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DownloadOutcome {
    /// Every byte is on disk.
    Complete(DownloadedFile),
    /// The caller stopped it; the bytes so far are kept as a partial file.
    Cancelled,
}

/// A complete download: where the file is, and the checksum of what was
/// written.
///
/// The fields are public because it is plain data: no rule links them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DownloadedFile {
    /// Where the file was written.
    pub path: PathBuf,
    /// The checksum of the file's content on disk, of the kind the
    /// catalogue gave for the file.
    pub checksum: Checksum,
}

/// Why a download could not go on. Adapters translate their library's
/// errors into these variants.
///
/// The `#[error]` texts are for logs and developers only. User-visible
/// text goes through the i18n layer, keyed on the variant.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum DownloadError {
    /// The catalogue refused the file: the repository is gated and the
    /// user has not been granted access.
    #[error("access to the file was refused")]
    AccessDenied,
    /// The catalogue has no such file, or its repository is private: a
    /// catalogue asked without the user's credentials may answer both the
    /// same way.
    #[error("file not found in the catalogue, or private")]
    NotFound,
    /// The catalogue could not be reached at all: no network, its address
    /// could not be found, or nothing answered there.
    #[error("the catalogue could not be reached")]
    Offline,
    /// The catalogue stopped answering: it did not start the download, or
    /// stopped sending bytes, for too long.
    #[error("the catalogue did not answer in time")]
    TimedOut,
    /// The catalogue refuses requests for a while, because too many were
    /// made. `retry_after` is how long it asked to wait, when it said.
    #[error("too many requests to the catalogue")]
    RateLimited {
        /// How long to wait before asking again, when the catalogue said.
        retry_after: Option<Duration>,
    },
    /// The connection failed or dropped during the download. The text
    /// comes from the underlying library and is meant for logs, never
    /// shown as is.
    #[error("network failure: {0}")]
    Network(String),
    /// The file could not be written, read back or deleted on disk. The
    /// text comes from the underlying library and is meant for logs, never
    /// shown as is.
    #[error("storage failure: {0}")]
    Storage(String),
}
