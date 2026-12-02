use std::path::{Path, PathBuf};

use libria_domain::LocalModel;

use crate::ports::{LibraryError, ModelLibrary};

/// A library that keeps its list in memory, knows the files a test puts
/// on the user's disk, and records the files it deletes, so use cases can
/// be tested without a disk. Like a real library, it deletes a model's
/// file only when the file is the library's.
#[derive(Debug, Default)]
pub struct FakeModelLibrary {
    models: Vec<LocalModel>,
    user_files: Vec<(PathBuf, u64)>,
    deleted_files: Vec<PathBuf>,
}

impl FakeModelLibrary {
    /// The same library, with a file of `size_bytes` bytes at `path` on
    /// the user's disk, ready to import.
    pub fn with_user_file(mut self, path: impl Into<PathBuf>, size_bytes: u64) -> Self {
        self.user_files.push((path.into(), size_bytes));
        self
    }

    /// Every file it deleted, oldest first.
    pub fn deleted_files(&self) -> &[PathBuf] {
        &self.deleted_files
    }

    fn position(&self, path: &Path) -> Option<usize> {
        self.models.iter().position(|model| model.path() == path)
    }
}

impl ModelLibrary for FakeModelLibrary {
    fn list(&self) -> Result<Vec<LocalModel>, LibraryError> {
        Ok(self.models.clone())
    }

    fn add(&mut self, model: &LocalModel) -> Result<(), LibraryError> {
        match self.position(model.path()) {
            Some(index) => self.models[index] = model.clone(),
            None => self.models.push(model.clone()),
        }
        Ok(())
    }

    fn remove(&mut self, path: &Path) -> Result<(), LibraryError> {
        let index = self.position(path).ok_or(LibraryError::NotInLibrary)?;
        let model = self.models.remove(index);
        if model.file_belongs_to_library() {
            self.deleted_files.push(model.path().to_owned());
        }
        Ok(())
    }

    fn import(&mut self, path: &Path) -> Result<LocalModel, LibraryError> {
        if let Some(index) = self.position(path) {
            return Ok(self.models[index].clone());
        }
        let (_, size_bytes) = self
            .user_files
            .iter()
            .find(|(user_file, _)| user_file == path)
            .ok_or(LibraryError::FileNotFound)?;
        let model =
            LocalModel::imported(path, *size_bytes).map_err(|_| LibraryError::FileNotFound)?;
        self.models.push(model.clone());
        Ok(model)
    }
}
