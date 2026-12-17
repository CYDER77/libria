/// Why the census could not run to its end. Each text says what to do or
/// where to look: it is shown to the developer who ran the census.
#[derive(Debug, thiserror::Error)]
pub(crate) enum CensusError {
    /// The command line cannot be read.
    #[error("{0}\n{usage}", usage = crate::options::USAGE)]
    Usage(String),
    /// A file or folder could not be read or written.
    #[error("{path}: {message}")]
    File {
        /// The file or folder.
        path: String,
        /// What went wrong.
        message: String,
    },
    /// The census runs offline and the hub's answer is not kept on disk.
    #[error("not in the cache, and --offline forbids asking the hub: {0}")]
    NotKept(String),
    /// The hub could not answer, even after waiting.
    #[error("the hub did not answer: {0}")]
    Hub(String),
    /// The watch list cannot be read.
    #[error("the watch list cannot be read: {0}")]
    Watchlist(String),
}

impl CensusError {
    /// The error of a file or folder at `path` that `error` stopped.
    pub(crate) fn file(path: &std::path::Path, error: &dyn std::fmt::Display) -> Self {
        Self::File {
            path: path.display().to_string(),
            message: error.to_string(),
        }
    }
}
