use std::path::{Path, PathBuf};

use libria_domain::{LocalModel, ModelFormat, Timestamp};

use crate::contract::model_library::LibraryDisk;
use crate::ports::{LibraryError, ModelLibrary};

/// A library that keeps its list in memory, with a disk of its own, also
/// in memory, so use cases can be tested without a real disk. Like a real
/// library, it checks a file's first bytes, or a folder's files, before
/// importing it, and deletes a model's files only when they are the
/// library's.
///
/// Files written through [`LibraryDisk`] go to `/disk/<name>`. Its disk
/// holds only files: a folder is there while a file is in it.
#[derive(Debug, Default)]
pub struct FakeModelLibrary {
    models: Vec<LocalModel>,
    files: Vec<(PathBuf, Vec<u8>)>,
    add_failure: Option<LibraryError>,
}

impl FakeModelLibrary {
    /// The same library, with a file holding `content` at `path` on its
    /// disk.
    pub fn with_file(mut self, path: impl Into<PathBuf>, content: &[u8]) -> Self {
        self.put(path.into(), content);
        self
    }

    /// The same library, with a GGUF file of `size_bytes` bytes at `path`
    /// on its disk, ready to import.
    pub fn with_gguf_file(self, path: impl Into<PathBuf>, size_bytes: usize) -> Self {
        let mut content = b"GGUF".to_vec();
        content.resize(size_bytes.max(content.len()), 0);
        self.with_file(path, &content)
    }

    /// The same library, but every model added is refused with `error`,
    /// as when its storage cannot be written.
    pub fn refusing_additions_with(self, error: LibraryError) -> Self {
        Self {
            add_failure: Some(error),
            ..self
        }
    }

    fn position(&self, path: &Path) -> Option<usize> {
        self.models.iter().position(|model| model.path() == path)
    }

    fn content(&self, path: &Path) -> Option<&[u8]> {
        self.files
            .iter()
            .find(|(file, _)| file == path)
            .map(|(_, content)| content.as_slice())
    }

    fn put(&mut self, path: PathBuf, content: &[u8]) {
        self.files.retain(|(file, _)| *file != path);
        self.files.push((path, content.to_vec()));
    }

    /// The files directly in the folder at `path`: their names and sizes.
    fn folder_files(&self, path: &Path) -> Vec<(String, u64)> {
        self.files
            .iter()
            .filter(|(file, _)| file.parent() == Some(path))
            .filter_map(|(file, content)| {
                let name = file.file_name()?.to_str()?.to_owned();
                Some((name, content.len() as u64))
            })
            .collect()
    }

    /// The model at `path`, a GGUF file or a safetensors folder, checked
    /// as a real library checks it.
    fn model_at(&self, path: &Path, added_at: Timestamp) -> Result<LocalModel, LibraryError> {
        let (format, size_bytes) = match self.content(path) {
            Some(content) => {
                let format =
                    ModelFormat::from_signature(content).ok_or(LibraryError::UnsupportedFormat)?;
                (format, content.len() as u64)
            }
            None if self.folder_exists(path) => {
                let files = self.folder_files(path);
                let format =
                    ModelFormat::from_folder_files(files.iter().map(|(name, _)| name.as_str()))
                        .ok_or(LibraryError::UnsupportedFormat)?;
                (format, files.iter().map(|(_, size)| size).sum())
            }
            None => return Err(LibraryError::FileNotFound),
        };
        LocalModel::imported(path, size_bytes, format, added_at)
            .map_err(|_| LibraryError::FileNotFound)
    }

    fn store(&mut self, model: &LocalModel) {
        match self.position(model.path()) {
            Some(index) => self.models[index] = model.clone(),
            None => self.models.push(model.clone()),
        }
    }
}

impl ModelLibrary for FakeModelLibrary {
    fn list(&self) -> Result<Vec<LocalModel>, LibraryError> {
        Ok(self.models.clone())
    }

    fn add(&mut self, model: &LocalModel) -> Result<(), LibraryError> {
        if let Some(error) = &self.add_failure {
            return Err(error.clone());
        }
        self.store(model);
        Ok(())
    }

    fn remove(&mut self, path: &Path) -> Result<(), LibraryError> {
        let index = self.position(path).ok_or(LibraryError::NotInLibrary)?;
        let model = self.models.remove(index);
        // A folder of this disk goes with its last file.
        for file in model.files_written() {
            self.delete_file(&file);
        }
        Ok(())
    }

    fn import(&mut self, path: &Path, added_at: Timestamp) -> Result<LocalModel, LibraryError> {
        if let Some(index) = self.position(path) {
            return Ok(self.models[index].clone());
        }
        let model = self.model_at(path, added_at)?;
        self.models.push(model.clone());
        Ok(model)
    }

    fn reconcile(&mut self) -> Result<(), LibraryError> {
        let present: Vec<bool> = self
            .models
            .iter()
            .map(|model| match model.format() {
                ModelFormat::Gguf => self.file_exists(model.path()),
                ModelFormat::Safetensors => self.folder_exists(model.path()),
            })
            .collect();
        for (model, present) in self.models.iter_mut().zip(present) {
            model.set_missing(!present);
        }
        Ok(())
    }
}

impl LibraryDisk for FakeModelLibrary {
    fn write_file(&mut self, name: &str, content: &[u8]) -> PathBuf {
        let path = Path::new("/disk").join(name);
        self.put(path.clone(), content);
        path
    }

    fn delete_file(&mut self, path: &Path) {
        self.files.retain(|(file, _)| file != path);
    }

    fn delete_folder(&mut self, path: &Path) {
        self.files
            .retain(|(file, _)| !file.starts_with(path) || file == path);
    }

    fn file_exists(&self, path: &Path) -> bool {
        self.content(path).is_some()
    }

    fn folder_exists(&self, path: &Path) -> bool {
        self.files
            .iter()
            .any(|(file, _)| file.starts_with(path) && file != path)
    }
}

#[cfg(test)]
mod tests {
    // The rules every library follows, the SQLite one included.
    mod contract {
        use crate::fakes::FakeModelLibrary;

        crate::model_library_contract!(FakeModelLibrary::default);
    }
}
