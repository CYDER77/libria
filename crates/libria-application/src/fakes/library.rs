use std::path::{Path, PathBuf};

use libria_domain::{
    EngineAbilities, HeaderFacts, LocalModel, ModelFormat, Reason, Timestamp, other_parts,
};

use crate::contract::model_library::LibraryDisk;
use crate::fakes::gguf_chat_header;
use crate::ports::{LibraryError, ModelLibrary};

/// A library that keeps its list in memory, with a disk of its own, also
/// in memory, so use cases can be tested without a real disk. Like a real
/// library, it checks a file, or a folder's files, before importing it, and
/// deletes a model's files only when they are the library's.
///
/// It reads no GGUF header: what each says is given with the file
/// ([`Self::with_gguf_model`]), and a file that starts like GGUF without
/// one has a damaged header.
///
/// Files written through [`LibraryDisk`] go to `/disk/<name>`. Its disk
/// holds only files: a folder is there while a file is in it.
#[derive(Debug, Default)]
pub struct FakeModelLibrary {
    models: Vec<LocalModel>,
    files: Vec<(PathBuf, Vec<u8>)>,
    /// What the header of each GGUF file says.
    headers: Vec<(PathBuf, HeaderFacts)>,
    add_failure: Option<LibraryError>,
}

impl FakeModelLibrary {
    /// The same library, with a file holding `content` at `path` on its
    /// disk.
    pub fn with_file(mut self, path: impl Into<PathBuf>, content: &[u8]) -> Self {
        self.put(path.into(), content);
        self
    }

    /// The same library, with the GGUF file of a chat model, of
    /// `size_bytes` bytes, at `path` on its disk, ready to import (see
    /// [`gguf_chat_header`]).
    pub fn with_gguf_file(self, path: impl Into<PathBuf>, size_bytes: usize) -> Self {
        self.with_gguf_model(path, &gguf_chat_header(), size_bytes)
    }

    /// The same, with a GGUF file whose header says `header`.
    pub fn with_gguf_model(
        mut self,
        path: impl Into<PathBuf>,
        header: &HeaderFacts,
        size_bytes: usize,
    ) -> Self {
        self.put_gguf(path.into(), header, size_bytes);
        self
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
        self.headers.retain(|(file, _)| *file != path);
        self.files.push((path, content.to_vec()));
    }

    fn put_gguf(&mut self, path: PathBuf, header: &HeaderFacts, size_bytes: usize) {
        let mut content = b"GGUF".to_vec();
        content.resize(size_bytes.max(content.len()), 0);
        self.put(path.clone(), &content);
        self.headers.push((path, header.clone()));
    }

    fn header(&self, path: &Path) -> Option<&HeaderFacts> {
        self.headers
            .iter()
            .find(|(file, _)| file == path)
            .map(|(_, header)| header)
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
    fn model_at(
        &self,
        path: &Path,
        added_at: Timestamp,
        gguf_engine: &EngineAbilities,
    ) -> Result<LocalModel, LibraryError> {
        let (format, size_bytes) = match self.content(path) {
            Some(content) => {
                let header = match self.header(path) {
                    Some(header) => header,
                    None if content.starts_with(b"GGUF") => {
                        return Err(LibraryError::Unusable(Reason::DamagedFile));
                    }
                    None => return Err(LibraryError::UnsupportedFormat),
                };
                if let Some(reason) = header.refusal(gguf_engine, content.len() as u64) {
                    return Err(LibraryError::Unusable(reason));
                }
                let mut size_bytes = content.len() as u64;
                for part in other_parts(path) {
                    size_bytes += self.part_size(&part, gguf_engine)?;
                }
                (ModelFormat::Gguf, size_bytes)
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

    /// The size of the file at `path`, a later part of a split model,
    /// checked as a real library checks it.
    fn part_size(&self, path: &Path, gguf_engine: &EngineAbilities) -> Result<u64, LibraryError> {
        let name = path.file_name().map(|name| name.to_string_lossy().into());
        let content = self
            .content(path)
            .ok_or(LibraryError::Unusable(Reason::MissingFiles(name)))?;
        let header = self
            .header(path)
            .ok_or(LibraryError::Unusable(Reason::DamagedFile))?;
        let size_bytes = content.len() as u64;
        match header.part_refusal(gguf_engine, size_bytes) {
            Some(reason) => Err(LibraryError::Unusable(reason)),
            None => Ok(size_bytes),
        }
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

    fn import(
        &mut self,
        path: &Path,
        added_at: Timestamp,
        gguf_engine: &EngineAbilities,
    ) -> Result<LocalModel, LibraryError> {
        if let Some(index) = self.position(path) {
            return Ok(self.models[index].clone());
        }
        let model = self.model_at(path, added_at, gguf_engine)?;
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

    fn write_gguf_file(&mut self, name: &str, header: &HeaderFacts, size: usize) -> PathBuf {
        let path = Path::new("/disk").join(name);
        self.put_gguf(path.clone(), header, size);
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
