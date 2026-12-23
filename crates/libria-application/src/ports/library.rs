use std::path::Path;

use libria_domain::{EngineAbilities, LocalModel, Reason, Timestamp};

/// The port through which the application keeps the list of models on
/// the user's disk, GGUF files and safetensors folders: those it
/// downloaded and those the user imported. Every call blocks until it is
/// done.
///
/// A model is known by its path, a file's or a folder's: two entries
/// never share one. The list outlives the app: an implementation keeps it
/// on disk.
pub trait ModelLibrary {
    /// Every model in the library, in the order they were added.
    fn list(&self) -> Result<Vec<LocalModel>, LibraryError>;

    /// Adds `model` as it is given, in place of any entry with the same
    /// path, which keeps its place in the list.
    fn add(&mut self, model: &LocalModel) -> Result<(), LibraryError>;

    /// Takes the model at `path` out of the library, and deletes its files
    /// only when they are the library's (see
    /// [`LocalModel::file_belongs_to_library`]): an imported file or
    /// folder is never deleted. Only the files the library wrote are
    /// deleted ([`LocalModel::files_written`]), then a safetensors model's
    /// folder once nothing else is left in it. A file already gone is no
    /// error. Returns [`LibraryError::NotInLibrary`] when no model has
    /// this path.
    fn remove(&mut self, path: &Path) -> Result<(), LibraryError>;

    /// Adds the model at `path`, already on the user's disk, where it is,
    /// without copying it, as added at `added_at`, and gives the new entry:
    /// a GGUF file, or the folder of a safetensors model, whose size is
    /// that of all its files. A model already in the library is not added
    /// twice: its entry is given as it is.
    ///
    /// It is checked first: [`LibraryError::FileNotFound`] when there is
    /// nothing at `path` or it cannot be read,
    /// [`LibraryError::UnsupportedFormat`] when it is a file whose start is
    /// no whole GGUF header, or a folder that does not hold a safetensors
    /// model (see `ModelFormat::from_folder_files`), and
    /// [`LibraryError::Unusable`] when the header of a GGUF file proves
    /// that `gguf_engine`, what the engine of GGUF models can run, cannot
    /// chat with it (see `HeaderFacts::refusal`).
    fn import(
        &mut self,
        path: &Path,
        added_at: Timestamp,
        gguf_engine: &EngineAbilities,
    ) -> Result<LocalModel, LibraryError>;

    /// Looks for every model on disk and records what it finds: a model
    /// whose file or folder is gone is marked missing, one that is back is
    /// not any more. No model leaves the library: it may come back, for
    /// example on a drive plugged in again.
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
    /// There is no file or folder to import at the requested path, or it
    /// cannot be read.
    #[error("file or folder not found or not readable")]
    FileNotFound,
    /// What is to be imported is not in a format a model can be loaded
    /// from: a file that is no GGUF file, or one whose header is damaged,
    /// or a folder that does not hold a safetensors model.
    #[error("neither a GGUF file nor a safetensors model's folder")]
    UnsupportedFormat,
    /// The GGUF file to be imported cannot chat, for this reason, which its
    /// own header gives.
    #[error("the file cannot be chatted with: {0:?}")]
    Unusable(Reason),
    /// The library's list or its files could not be read or written. The
    /// text comes from the underlying library and is meant for logs, never
    /// shown as is.
    #[error("storage failure: {0}")]
    Storage(String),
}
