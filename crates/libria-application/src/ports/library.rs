use std::path::Path;

use libria_domain::{LocalModel, Timestamp};

/// The port through which the application keeps the list of model files
/// on the user's disk: those it downloaded and those the user imported.
/// Every call blocks until it is done.
///
/// A model is known by its file's path: two entries never share one. The
/// list outlives the app: an implementation keeps it on disk.
pub trait ModelLibrary {
    /// Every model in the library, in the order they were added.
    fn list(&self) -> Result<Vec<LocalModel>, LibraryError>;

    /// Adds `model` as it is given, in place of any entry with the same
    /// path, which keeps its place in the list.
    fn add(&mut self, model: &LocalModel) -> Result<(), LibraryError>;

    /// Takes the model at `path` out of the library, and deletes its file
    /// only when the file is the library's (see
    /// [`LocalModel::file_belongs_to_library`]): an imported file is never
    /// deleted. A file already gone is no error. Returns
    /// [`LibraryError::NotInLibrary`] when no model has this path.
    fn remove(&mut self, path: &Path) -> Result<(), LibraryError>;

    /// Adds the file at `path`, already on the user's disk, where it is,
    /// without copying it, as added at `added_at`, and gives the new entry.
    /// A file already in the library is not added twice: its entry is
    /// given as it is.
    ///
    /// The file is checked first: [`LibraryError::FileNotFound`] when
    /// there is no file at `path` or it cannot be read,
    /// [`LibraryError::UnsupportedFormat`] when it does not start like a
    /// GGUF file.
    fn import(&mut self, path: &Path, added_at: Timestamp) -> Result<LocalModel, LibraryError>;

    /// Looks for every model's file on disk and records what it finds:
    /// a model whose file is gone is marked missing, one whose file is
    /// back is not any more. No model leaves the library: a file may come
    /// back, for example on a drive plugged in again.
    fn reconcile(&mut self) -> Result<(), LibraryError>;
}

/// Why the library could not do what was asked. Adapters translate their
/// library's errors into these variants.
///
/// The `#[error]` texts are for logs and developers only. User-visible
/// text goes through the i18n layer, keyed on the variant.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum LibraryError {
    /// No model of the library has the requested path.
    #[error("no model of the library has this path")]
    NotInLibrary,
    /// There is no file to import at the requested path, or it cannot be
    /// read.
    #[error("file not found or not readable")]
    FileNotFound,
    /// The file to import is not in a format a model can be loaded from:
    /// it does not start like a GGUF file.
    #[error("the file is not a GGUF model")]
    UnsupportedFormat,
    /// The library's list or its files could not be read or written. The
    /// text comes from the underlying library and is meant for logs, never
    /// shown as is.
    #[error("storage failure: {0}")]
    Storage(String),
}
