use std::path::{Path, PathBuf};

use crate::{DomainError, RemoteFile};

/// Where a model of the library came from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ModelOrigin {
    /// Downloaded from this file of the catalogue. The library wrote the
    /// file, so the file is the library's.
    Downloaded(RemoteFile),
    /// Imported from a file already on the user's disk. The library refers
    /// to it where it is: the file stays the user's.
    Imported,
}

/// A model file on the user's disk, in the library: where it is, how
/// large it is, and where it came from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalModel {
    path: PathBuf,
    size_bytes: u64,
    origin: ModelOrigin,
}

impl LocalModel {
    /// A model downloaded from `source` and written at `path`; its size is
    /// the size of the catalogue's file. Returns
    /// [`DomainError::EmptyModelPath`] when the path is empty.
    pub fn downloaded(path: impl Into<PathBuf>, source: RemoteFile) -> Result<Self, DomainError> {
        let size_bytes = source.file.size_bytes();
        Self::new(path.into(), size_bytes, ModelOrigin::Downloaded(source))
    }

    /// A model the user already had at `path`, of `size_bytes` bytes.
    /// Returns [`DomainError::EmptyModelPath`] when the path is empty.
    pub fn imported(path: impl Into<PathBuf>, size_bytes: u64) -> Result<Self, DomainError> {
        Self::new(path.into(), size_bytes, ModelOrigin::Imported)
    }

    fn new(path: PathBuf, size_bytes: u64, origin: ModelOrigin) -> Result<Self, DomainError> {
        if path.as_os_str().is_empty() {
            return Err(DomainError::EmptyModelPath);
        }
        Ok(Self {
            path,
            size_bytes,
            origin,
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

    /// Whether the file is the library's, to delete when the model leaves
    /// the library. Only a downloaded file is: an imported file stays the
    /// user's, and removing it from the library must never delete it.
    pub fn file_belongs_to_library(&self) -> bool {
        matches!(self.origin, ModelOrigin::Downloaded(_))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ModelFile, RepositoryId, Sha256};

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

    #[test]
    fn a_downloaded_model_has_the_size_of_its_catalogue_file_and_remembers_it() {
        let model = LocalModel::downloaded("/models/qwen.gguf", some_remote_file()).unwrap();

        assert_eq!(model.path(), Path::new("/models/qwen.gguf"));
        assert_eq!(model.size_bytes(), 491_400_032);
        assert_eq!(model.origin(), &ModelOrigin::Downloaded(some_remote_file()));
    }

    #[test]
    fn an_imported_model_keeps_its_path_and_size() {
        let model = LocalModel::imported("/home/me/llama.gguf", 4_000).unwrap();

        assert_eq!(model.path(), Path::new("/home/me/llama.gguf"));
        assert_eq!(model.size_bytes(), 4_000);
        assert_eq!(model.origin(), &ModelOrigin::Imported);
    }

    #[test]
    fn an_empty_path_is_rejected() {
        assert_eq!(
            LocalModel::downloaded("", some_remote_file()),
            Err(DomainError::EmptyModelPath)
        );
        assert_eq!(
            LocalModel::imported("", 4_000),
            Err(DomainError::EmptyModelPath)
        );
    }

    #[test]
    fn only_a_downloaded_file_belongs_to_the_library() {
        let downloaded = LocalModel::downloaded("/models/qwen.gguf", some_remote_file()).unwrap();
        let imported = LocalModel::imported("/home/me/llama.gguf", 4_000).unwrap();

        assert!(downloaded.file_belongs_to_library());
        assert!(!imported.file_belongs_to_library());
    }
}
