use std::path::{Path, PathBuf};

use crate::{DomainError, ModelDescriptor, ModelFormat, RemoteFile, Timestamp};

/// Where a model of the library came from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ModelOrigin {
    /// Downloaded from a file of the catalogue. The library wrote the
    /// file, so the file is the library's.
    Downloaded {
        /// The catalogue's file: its repository, name, size and SHA-256.
        file: RemoteFile,
        /// The licence its repository declared, as the catalogue names it
        /// ("apache-2.0", "llama3.1"...), or `None` when it declared none.
        licence: Option<String>,
    },
    /// Imported from a file already on the user's disk. The library refers
    /// to it where it is: the file stays the user's.
    Imported,
}

/// A model file on the user's disk, in the library: where it is, how
/// large it is, where it came from, when it was added, and whether its
/// file was missing when the library last looked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalModel {
    path: PathBuf,
    size_bytes: u64,
    origin: ModelOrigin,
    added_at: Timestamp,
    missing: bool,
}

impl LocalModel {
    /// A model downloaded from `source`, whose repository declared
    /// `licence`, written at `path` and added at `added_at`; its size is
    /// the size of the catalogue's file. Returns
    /// [`DomainError::EmptyModelPath`] when the path is empty.
    pub fn downloaded(
        path: impl Into<PathBuf>,
        source: RemoteFile,
        licence: Option<String>,
        added_at: Timestamp,
    ) -> Result<Self, DomainError> {
        let size_bytes = source.file.size_bytes();
        let origin = ModelOrigin::Downloaded {
            file: source,
            licence,
        };
        Self::new(path.into(), size_bytes, origin, added_at)
    }

    /// A model the user already had at `path`, of `size_bytes` bytes,
    /// added at `added_at`. Returns [`DomainError::EmptyModelPath`] when
    /// the path is empty.
    pub fn imported(
        path: impl Into<PathBuf>,
        size_bytes: u64,
        added_at: Timestamp,
    ) -> Result<Self, DomainError> {
        Self::new(path.into(), size_bytes, ModelOrigin::Imported, added_at)
    }

    fn new(
        path: PathBuf,
        size_bytes: u64,
        origin: ModelOrigin,
        added_at: Timestamp,
    ) -> Result<Self, DomainError> {
        if path.as_os_str().is_empty() {
            return Err(DomainError::EmptyModelPath);
        }
        Ok(Self {
            path,
            size_bytes,
            origin,
            added_at,
            missing: false,
        })
    }

    /// Where the file is on disk.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// The file's size, in bytes.
    pub fn size_bytes(&self) -> u64 {
        self.size_bytes
    }

    /// Where the model came from.
    pub fn origin(&self) -> &ModelOrigin {
        &self.origin
    }

    /// The licence its repository declared, for a downloaded model that has
    /// one. An imported file's licence is not known.
    pub fn licence(&self) -> Option<&str> {
        match &self.origin {
            ModelOrigin::Downloaded { licence, .. } => licence.as_deref(),
            ModelOrigin::Imported => None,
        }
    }

    /// When the model entered the library.
    pub fn added_at(&self) -> Timestamp {
        self.added_at
    }

    /// Whether its file was gone when the library last looked: deleted,
    /// moved, or on a drive that is not plugged in. The model stays in the
    /// library, so that it comes back when its file does.
    pub fn is_missing(&self) -> bool {
        self.missing
    }

    /// Records whether the library found the model's file on disk.
    pub fn set_missing(&mut self, missing: bool) {
        self.missing = missing;
    }

    /// Whether the file is the library's, to delete when the model leaves
    /// the library. Only a downloaded file is: an imported file stays the
    /// user's, and removing it from the library must never delete it.
    pub fn file_belongs_to_library(&self) -> bool {
        matches!(self.origin, ModelOrigin::Downloaded { .. })
    }

    /// The name of its file, which the model is known by on screen; empty
    /// when the path names no file.
    pub fn file_name(&self) -> String {
        self.path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default()
    }

    /// The model for the engine to load, named after its file. Every model
    /// of the library is GGUF: an import accepts no other format, and the
    /// catalogue lists only GGUF files. Returns
    /// [`DomainError::EmptyModelName`] when the path names no file.
    pub fn descriptor(&self) -> Result<ModelDescriptor, DomainError> {
        ModelDescriptor::new(self.file_name(), self.path.clone(), ModelFormat::Gguf)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ModelFile, ModelFormat, RepositoryId, Sha256};

    fn some_remote_file() -> RemoteFile {
        RemoteFile {
            repository: RepositoryId::new("Qwen/Qwen2.5-0.5B-Instruct-GGUF").unwrap(),
            file: ModelFile::new(
                "qwen2.5-0.5b-instruct-q4_k_m.gguf",
                491_400_032,
                Sha256::from_hex(&"ab".repeat(32)).unwrap(),
            )
            .unwrap(),
        }
    }

    fn at(millis: i64) -> Timestamp {
        Timestamp::from_unix_millis(millis)
    }

    fn downloaded() -> LocalModel {
        LocalModel::downloaded(
            "/models/qwen.gguf",
            some_remote_file(),
            Some("apache-2.0".to_owned()),
            at(1_000),
        )
        .unwrap()
    }

    fn imported() -> LocalModel {
        LocalModel::imported("/home/me/llama.gguf", 4_000, at(2_000)).unwrap()
    }

    #[test]
    fn a_downloaded_model_has_the_size_of_its_catalogue_file_and_remembers_it() {
        let model = downloaded();

        assert_eq!(model.path(), Path::new("/models/qwen.gguf"));
        assert_eq!(model.size_bytes(), 491_400_032);
        assert_eq!(
            model.origin(),
            &ModelOrigin::Downloaded {
                file: some_remote_file(),
                licence: Some("apache-2.0".to_owned()),
            }
        );
        assert_eq!(model.licence(), Some("apache-2.0"));
        assert_eq!(model.added_at(), at(1_000));
    }

    #[test]
    fn an_imported_model_keeps_its_path_size_and_time_and_has_no_licence() {
        let model = imported();

        assert_eq!(model.path(), Path::new("/home/me/llama.gguf"));
        assert_eq!(model.size_bytes(), 4_000);
        assert_eq!(model.origin(), &ModelOrigin::Imported);
        assert_eq!(model.licence(), None);
        assert_eq!(model.added_at(), at(2_000));
    }

    #[test]
    fn an_empty_path_is_rejected() {
        assert_eq!(
            LocalModel::downloaded("", some_remote_file(), None, at(0)),
            Err(DomainError::EmptyModelPath)
        );
        assert_eq!(
            LocalModel::imported("", 4_000, at(0)),
            Err(DomainError::EmptyModelPath)
        );
    }

    #[test]
    fn only_a_downloaded_file_belongs_to_the_library() {
        assert!(downloaded().file_belongs_to_library());
        assert!(!imported().file_belongs_to_library());
    }

    #[test]
    fn a_new_model_s_file_is_not_missing() {
        assert!(!downloaded().is_missing());
        assert!(!imported().is_missing());
    }

    #[test]
    fn a_model_whose_file_was_missing_can_be_found_again() {
        let mut model = imported();

        model.set_missing(true);
        assert!(model.is_missing());
        model.set_missing(false);
        assert!(!model.is_missing());
    }

    #[test]
    fn a_model_is_named_after_its_file() {
        assert_eq!(downloaded().file_name(), "qwen.gguf");
        assert_eq!(imported().file_name(), "llama.gguf");
        assert_eq!(
            LocalModel::imported("/", 4_000, at(0)).unwrap().file_name(),
            ""
        );
    }

    #[test]
    fn a_model_is_loaded_as_gguf_and_named_after_its_file() {
        let descriptor = downloaded().descriptor().unwrap();

        assert_eq!(descriptor.display_name(), "qwen.gguf");
        assert_eq!(descriptor.path(), Path::new("/models/qwen.gguf"));
        assert_eq!(descriptor.format(), ModelFormat::Gguf);
    }

    #[test]
    fn a_model_whose_path_names_no_file_cannot_be_loaded() {
        let model = LocalModel::imported("/", 4_000, at(0)).unwrap();

        assert_eq!(model.descriptor(), Err(DomainError::EmptyModelName));
    }
}
