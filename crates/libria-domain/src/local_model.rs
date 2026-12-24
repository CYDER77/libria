use std::path::{Path, PathBuf};

use crate::{DomainError, ModelDescriptor, ModelFile, ModelFormat, RemotePackage, Timestamp};

/// Where a model of the library came from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ModelOrigin {
    /// Downloaded from the catalogue. The library wrote its files, so they
    /// are the library's.
    Downloaded {
        /// The catalogue's package: its repository, and each file's name,
        /// size and checksum.
        package: RemotePackage,
        /// The licence its repository declared, as the catalogue names it
        /// ("apache-2.0", "llama3.1"...), or `None` when it declared none.
        licence: Option<String>,
    },
    /// Imported from a file or a folder already on the user's disk. The
    /// library refers to it where it is: it stays the user's.
    Imported,
}

/// A model on the user's disk, in the library: where it is (a GGUF file,
/// or the folder of a safetensors model), its format, how large it is,
/// where it came from, when it was added, and whether it was missing
/// when the library last looked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalModel {
    path: PathBuf,
    format: ModelFormat,
    size_bytes: u64,
    origin: ModelOrigin,
    added_at: Timestamp,
    missing: bool,
}

impl LocalModel {
    /// A model downloaded from `source`, whose repository declared
    /// `licence`, written at `path` (its GGUF file, or the folder of its
    /// safetensors files) and added at `added_at`; its format and size are
    /// those of the package. Returns [`DomainError::EmptyModelPath`] when
    /// the path is empty.
    pub fn downloaded(
        path: impl Into<PathBuf>,
        source: RemotePackage,
        licence: Option<String>,
        added_at: Timestamp,
    ) -> Result<Self, DomainError> {
        let format = source.package.format();
        let size_bytes = source.package.size_bytes();
        let origin = ModelOrigin::Downloaded {
            package: source,
            licence,
        };
        Self::new(path.into(), format, size_bytes, origin, added_at)
    }

    /// A model the user already had at `path`, in `format`, of
    /// `size_bytes` bytes (all its files for a folder), added at
    /// `added_at`. Returns [`DomainError::EmptyModelPath`] when the path is
    /// empty.
    pub fn imported(
        path: impl Into<PathBuf>,
        size_bytes: u64,
        format: ModelFormat,
        added_at: Timestamp,
    ) -> Result<Self, DomainError> {
        Self::new(
            path.into(),
            format,
            size_bytes,
            ModelOrigin::Imported,
            added_at,
        )
    }

    fn new(
        path: PathBuf,
        format: ModelFormat,
        size_bytes: u64,
        origin: ModelOrigin,
        added_at: Timestamp,
    ) -> Result<Self, DomainError> {
        if path.as_os_str().is_empty() {
            return Err(DomainError::EmptyModelPath);
        }
        Ok(Self {
            path,
            format,
            size_bytes,
            origin,
            added_at,
            missing: false,
        })
    }

    /// Where the model is on disk: its GGUF file, or its folder.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Its format, which says whether its path is a file or a folder and
    /// which engine loads it.
    pub fn format(&self) -> ModelFormat {
        self.format
    }

    /// Its size, in bytes: all its files together for a folder.
    pub fn size_bytes(&self) -> u64 {
        self.size_bytes
    }

    /// Where the model came from.
    pub fn origin(&self) -> &ModelOrigin {
        &self.origin
    }

    /// The licence its repository declared, for a downloaded model that has
    /// one. An imported model's licence is not known.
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

    /// Whether it was gone when the library last looked: deleted, moved,
    /// or on a drive that is not plugged in. The model stays in the
    /// library, so that it comes back when it does.
    pub fn is_missing(&self) -> bool {
        self.missing
    }

    /// Records whether the library found the model on disk.
    pub fn set_missing(&mut self, missing: bool) {
        self.missing = missing;
    }

    /// Whether its files are the library's, to delete when the model
    /// leaves the library. Only a downloaded model's are: an imported file
    /// or folder stays the user's, and removing it from the library must
    /// never delete it.
    pub fn file_belongs_to_library(&self) -> bool {
        matches!(self.origin, ModelOrigin::Downloaded { .. })
    }

    /// The files the library wrote for the model, which leave with it: the
    /// GGUF file, every part of a split one, side by side, or each file of
    /// the package in the safetensors folder. None for an imported model.
    /// Only these are deleted, so a file the folder holds besides, such as a
    /// GGUF file of the same repository, is kept.
    pub fn files_written(&self) -> Vec<PathBuf> {
        let ModelOrigin::Downloaded { package, .. } = &self.origin else {
            return Vec::new();
        };
        match self.format {
            ModelFormat::Gguf => {
                let beside = |file: &ModelFile| self.path.with_file_name(file.base_name());
                let later_parts = package.package.files().iter().skip(1);
                std::iter::once(self.path.clone())
                    .chain(later_parts.map(beside))
                    .collect()
            }
            ModelFormat::Safetensors => package
                .package
                .files()
                .iter()
                .map(|file| self.path.join(file.name()))
                .collect(),
        }
    }

    /// The name of its file or folder, which the model is known by on
    /// screen; empty when the path names none.
    pub fn name(&self) -> String {
        self.path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default()
    }

    /// The model for the engine to load, in its format, named after its
    /// file or folder. Returns [`DomainError::EmptyModelName`] when the
    /// path names none.
    pub fn descriptor(&self) -> Result<ModelDescriptor, DomainError> {
        ModelDescriptor::new(self.name(), self.path.clone(), self.format)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{GitBlobSha1, ModelFile, ModelFormat, ModelPackage, RepositoryId, Sha256};

    fn gguf_package() -> RemotePackage {
        let file = ModelFile::new(
            "qwen2.5-0.5b-instruct-q4_k_m.gguf",
            491_400_032,
            Sha256::from_hex(&"ab".repeat(32)).unwrap(),
        )
        .unwrap();
        RemotePackage {
            repository: RepositoryId::new("Qwen/Qwen2.5-0.5B-Instruct-GGUF").unwrap(),
            package: ModelPackage::new(ModelFormat::Gguf, vec![file]).unwrap(),
        }
    }

    fn split_package() -> RemotePackage {
        let files = [
            "Q8_0/qwen-Q8_0-00001-of-00002.gguf",
            "Q8_0/qwen-Q8_0-00002-of-00002.gguf",
        ]
        .map(|name| ModelFile::new(name, 1_000, Sha256::from_hex(&"ab".repeat(32)).unwrap()));
        RemotePackage {
            repository: RepositoryId::new("Qwen/Qwen2.5-7B-Instruct-GGUF").unwrap(),
            package: ModelPackage::new(ModelFormat::Gguf, files.map(Result::unwrap).into())
                .unwrap(),
        }
    }

    #[test]
    fn a_split_model_wrote_every_part_beside_the_one_it_is_loaded_from() {
        let model = LocalModel::downloaded(
            "/models/Qwen/Q8_0/qwen-Q8_0-00001-of-00002.gguf",
            split_package(),
            None,
            at(1_000),
        )
        .unwrap();

        assert_eq!(
            model.files_written(),
            [
                Path::new("/models/Qwen/Q8_0/qwen-Q8_0-00001-of-00002.gguf"),
                Path::new("/models/Qwen/Q8_0/qwen-Q8_0-00002-of-00002.gguf"),
            ]
        );
        assert_eq!(model.size_bytes(), 2_000);
    }

    fn safetensors_package() -> RemotePackage {
        let blob = GitBlobSha1::from_hex(&"cd".repeat(20)).unwrap();
        let files = vec![
            ModelFile::new(
                "model.safetensors",
                988_097_824,
                Sha256::from_hex(&"ef".repeat(32)).unwrap(),
            )
            .unwrap(),
            ModelFile::new("config.json", 659, blob.clone()).unwrap(),
            ModelFile::new("tokenizer.json", 7_031_645, blob.clone()).unwrap(),
            ModelFile::new("tokenizer_config.json", 7_305, blob).unwrap(),
        ];
        RemotePackage {
            repository: RepositoryId::new("Qwen/Qwen2.5-0.5B-Instruct").unwrap(),
            package: ModelPackage::new(ModelFormat::Safetensors, files).unwrap(),
        }
    }

    fn at(millis: i64) -> Timestamp {
        Timestamp::from_unix_millis(millis)
    }

    fn downloaded() -> LocalModel {
        LocalModel::downloaded(
            "/models/qwen.gguf",
            gguf_package(),
            Some("apache-2.0".to_owned()),
            at(1_000),
        )
        .unwrap()
    }

    fn downloaded_folder() -> LocalModel {
        LocalModel::downloaded(
            "/models/Qwen/Qwen2.5-0.5B-Instruct",
            safetensors_package(),
            Some("apache-2.0".to_owned()),
            at(1_500),
        )
        .unwrap()
    }

    fn imported() -> LocalModel {
        LocalModel::imported("/home/me/llama.gguf", 4_000, ModelFormat::Gguf, at(2_000)).unwrap()
    }

    fn imported_folder() -> LocalModel {
        LocalModel::imported(
            "/home/me/models/Qwen2.5-0.5B-Instruct",
            990_000_000,
            ModelFormat::Safetensors,
            at(3_000),
        )
        .unwrap()
    }

    #[test]
    fn a_downloaded_model_has_the_size_and_format_of_its_package_and_remembers_it() {
        let model = downloaded();

        assert_eq!(model.path(), Path::new("/models/qwen.gguf"));
        assert_eq!(model.format(), ModelFormat::Gguf);
        assert_eq!(model.size_bytes(), 491_400_032);
        assert_eq!(
            model.origin(),
            &ModelOrigin::Downloaded {
                package: gguf_package(),
                licence: Some("apache-2.0".to_owned()),
            }
        );
        assert_eq!(model.licence(), Some("apache-2.0"));
        assert_eq!(model.added_at(), at(1_000));
    }

    #[test]
    fn a_downloaded_safetensors_model_is_a_folder_the_size_of_all_its_files() {
        let model = downloaded_folder();

        assert_eq!(model.format(), ModelFormat::Safetensors);
        assert_eq!(model.size_bytes(), 988_097_824 + 659 + 7_031_645 + 7_305);
    }

    #[test]
    fn an_imported_model_keeps_its_path_size_format_and_time_and_has_no_licence() {
        let model = imported_folder();

        assert_eq!(
            model.path(),
            Path::new("/home/me/models/Qwen2.5-0.5B-Instruct")
        );
        assert_eq!(model.size_bytes(), 990_000_000);
        assert_eq!(model.format(), ModelFormat::Safetensors);
        assert_eq!(model.origin(), &ModelOrigin::Imported);
        assert_eq!(model.licence(), None);
        assert_eq!(model.added_at(), at(3_000));
    }

    #[test]
    fn an_empty_path_is_rejected() {
        assert_eq!(
            LocalModel::downloaded("", gguf_package(), None, at(0)),
            Err(DomainError::EmptyModelPath)
        );
        assert_eq!(
            LocalModel::imported("", 4_000, ModelFormat::Gguf, at(0)),
            Err(DomainError::EmptyModelPath)
        );
    }

    #[test]
    fn only_a_downloaded_model_s_files_belong_to_the_library() {
        assert!(downloaded().file_belongs_to_library());
        assert!(downloaded_folder().file_belongs_to_library());
        assert!(!imported().file_belongs_to_library());
        assert!(!imported_folder().file_belongs_to_library());
    }

    #[test]
    fn the_files_the_library_wrote_are_the_gguf_file_or_each_file_in_the_folder() {
        let folder = Path::new("/models/Qwen/Qwen2.5-0.5B-Instruct");

        assert_eq!(
            downloaded().files_written(),
            [PathBuf::from("/models/qwen.gguf")]
        );
        assert_eq!(
            downloaded_folder().files_written(),
            [
                folder.join("model.safetensors"),
                folder.join("config.json"),
                folder.join("tokenizer.json"),
                folder.join("tokenizer_config.json"),
            ]
        );
        assert_eq!(imported().files_written(), Vec::<PathBuf>::new());
        assert_eq!(imported_folder().files_written(), Vec::<PathBuf>::new());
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
    fn a_model_is_named_after_its_file_or_its_folder() {
        assert_eq!(downloaded().name(), "qwen.gguf");
        assert_eq!(imported().name(), "llama.gguf");
        assert_eq!(downloaded_folder().name(), "Qwen2.5-0.5B-Instruct");
        assert_eq!(
            LocalModel::imported("/", 4_000, ModelFormat::Gguf, at(0))
                .unwrap()
                .name(),
            ""
        );
    }

    #[test]
    fn a_model_is_loaded_in_its_format_and_named_after_its_file_or_folder() {
        let gguf = downloaded().descriptor().unwrap();
        let safetensors = imported_folder().descriptor().unwrap();

        assert_eq!(gguf.display_name(), "qwen.gguf");
        assert_eq!(gguf.path(), Path::new("/models/qwen.gguf"));
        assert_eq!(gguf.format(), ModelFormat::Gguf);
        assert_eq!(safetensors.display_name(), "Qwen2.5-0.5B-Instruct");
        assert_eq!(
            safetensors.path(),
            Path::new("/home/me/models/Qwen2.5-0.5B-Instruct")
        );
        assert_eq!(safetensors.format(), ModelFormat::Safetensors);
    }

    #[test]
    fn a_model_whose_path_names_no_file_cannot_be_loaded() {
        let model = LocalModel::imported("/", 4_000, ModelFormat::Gguf, at(0)).unwrap();

        assert_eq!(model.descriptor(), Err(DomainError::EmptyModelName));
    }
}
