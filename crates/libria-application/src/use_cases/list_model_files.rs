use libria_domain::{MemoryFit, ModelFile, RemoteFile, RepositoryId, estimate_memory_fit};

use crate::ApplicationError;
use crate::ports::{ModelCatalog, ModelDownloader, SystemMemory};

/// The files of a repository, as the user chooses among them, and the
/// memory the estimates were made for.
///
/// The fields are public because it is plain data: no rule links them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepositoryFiles {
    /// The memory the computer had to spare when the files were listed,
    /// or `None` when the system did not say.
    pub available_memory: Option<u64>,
    /// The files, smallest first.
    pub files: Vec<FileChoice>,
}

/// One file the user may download, with what helps them choose it.
///
/// The fields are public because it is plain data: no rule links them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileChoice {
    /// The file: its name, size, quantization and checksum.
    pub file: ModelFile,
    /// Whether it is likely to fit in the memory to spare, or `None` when
    /// the system did not say how much there is.
    pub memory_fit: Option<MemoryFit>,
    /// The bytes an earlier download left on disk, which the next one
    /// continues from; 0 when there are none.
    pub partial_bytes: u64,
}

/// Use case: the user opens a repository of the catalogue to choose a
/// file, often among several quantizations of one model. Gives the files
/// a model can be loaded from, smallest first, each with whether it is
/// likely to fit in the memory the computer has to spare now (see
/// [`estimate_memory_fit`]) and the bytes an earlier download left.
///
/// The parts of a model split into several files are left out: one part
/// alone cannot be loaded, and downloading them together is not supported
/// yet. So are the multi-token prediction heads, which only speed up the
/// model they go with and cannot chat alone. A partial file that cannot be
/// measured counts as none: the download itself will say what is wrong.
pub fn list_model_files(
    catalog: &dyn ModelCatalog,
    memory: &dyn SystemMemory,
    downloader: &dyn ModelDownloader,
    repository: &RepositoryId,
) -> Result<RepositoryFiles, ApplicationError> {
    let available_memory = memory.available_bytes();
    let mut files: Vec<FileChoice> = catalog
        .list_files(repository)?
        .into_iter()
        .filter(|file| !file.is_split_part() && !file.is_multi_token_prediction_head())
        .map(|file| {
            let remote = RemoteFile {
                repository: repository.clone(),
                file,
            };
            FileChoice {
                memory_fit: available_memory
                    .map(|memory| estimate_memory_fit(remote.file.size_bytes(), memory)),
                partial_bytes: downloader.partial_size(&remote).unwrap_or(0),
                file: remote.file,
            }
        })
        .collect();
    files.sort_by_key(|choice| choice.file.size_bytes());
    Ok(RepositoryFiles {
        available_memory,
        files,
    })
}

#[cfg(test)]
mod tests {
    use libria_domain::{Quantization, Sha256};

    use super::*;
    use crate::fakes::{FakeModelCatalog, FakeModelDownloader, FakeSystemMemory};
    use crate::ports::CatalogError;

    const GIB: u64 = 1024 * 1024 * 1024;

    fn repository() -> RepositoryId {
        RepositoryId::new("Qwen/Qwen2.5-7B-Instruct-GGUF").unwrap()
    }

    fn file(name: &str, size_bytes: u64) -> ModelFile {
        ModelFile::new(
            name,
            size_bytes,
            Sha256::from_hex(&"ab".repeat(32)).unwrap(),
        )
        .unwrap()
    }

    fn catalog_with(files: Vec<ModelFile>) -> FakeModelCatalog {
        FakeModelCatalog::default().with_files(repository(), files)
    }

    fn list(
        catalog: &FakeModelCatalog,
        memory: FakeSystemMemory,
        downloader: &FakeModelDownloader,
    ) -> RepositoryFiles {
        list_model_files(catalog, &memory, downloader, &repository()).unwrap()
    }

    fn names(listed: &RepositoryFiles) -> Vec<&str> {
        listed
            .files
            .iter()
            .map(|choice| choice.file.name())
            .collect()
    }

    #[test]
    fn the_files_of_a_repository_come_with_their_quantization_smallest_first() {
        let catalog = catalog_with(vec![
            file("qwen2.5-7b-instruct-q8_0.gguf", 8 * GIB),
            file("qwen2.5-7b-instruct-q4_k_m.gguf", 4 * GIB),
            file("qwen2.5-7b-instruct-fp16.gguf", 15 * GIB),
        ]);

        let listed = list(
            &catalog,
            FakeSystemMemory::with_available(16 * GIB),
            &FakeModelDownloader::default(),
        );

        let labels: Vec<_> = listed
            .files
            .iter()
            .map(|choice| choice.file.quantization().map(Quantization::label))
            .collect();
        assert_eq!(labels, [Some("Q4_K_M"), Some("Q8_0"), Some("F16")]);
    }

    #[test]
    fn each_file_says_whether_it_fits_in_the_memory_to_spare() {
        let catalog = catalog_with(vec![
            file("small-q4_k_m.gguf", 4 * GIB),
            file("medium-q8_0.gguf", 9 * GIB),
            file("large-f16.gguf", 15 * GIB),
        ]);

        let listed = list(
            &catalog,
            FakeSystemMemory::with_available(10 * GIB),
            &FakeModelDownloader::default(),
        );

        let fits: Vec<_> = listed
            .files
            .iter()
            .map(|choice| choice.memory_fit)
            .collect();
        assert_eq!(
            fits,
            [
                Some(MemoryFit::Fits),
                Some(MemoryFit::Tight),
                Some(MemoryFit::TooLarge)
            ]
        );
        assert_eq!(listed.available_memory, Some(10 * GIB));
    }

    #[test]
    fn when_the_system_does_not_say_its_memory_no_file_gets_an_estimate() {
        let catalog = catalog_with(vec![file("small-q4_k_m.gguf", 4 * GIB)]);

        let listed = list(
            &catalog,
            FakeSystemMemory::unknown(),
            &FakeModelDownloader::default(),
        );

        assert_eq!(listed.available_memory, None);
        assert_eq!(listed.files[0].memory_fit, None);
    }

    #[test]
    fn a_file_partly_downloaded_before_gives_the_bytes_already_on_disk() {
        let partial = file("small-q4_k_m.gguf", 4_000);
        let catalog = catalog_with(vec![partial.clone(), file("other-q8_0.gguf", 8_000)]);
        let downloader = FakeModelDownloader::default().with_partial_file(
            &RemoteFile {
                repository: repository(),
                file: partial,
            },
            1_400,
        );

        let listed = list(&catalog, FakeSystemMemory::unknown(), &downloader);

        let partial_bytes: Vec<_> = listed
            .files
            .iter()
            .map(|choice| choice.partial_bytes)
            .collect();
        assert_eq!(partial_bytes, [1_400, 0]);
    }

    #[test]
    fn the_parts_of_a_split_model_are_left_out() {
        let catalog = catalog_with(vec![
            file("Qwen2.5-7B-Instruct-Q4_K_M.gguf", 4 * GIB),
            file("Qwen2.5-7B-Instruct-F16-00001-of-00002.gguf", 8 * GIB),
            file("Qwen2.5-7B-Instruct-F16-00002-of-00002.gguf", 7 * GIB),
        ]);

        let listed = list(
            &catalog,
            FakeSystemMemory::unknown(),
            &FakeModelDownloader::default(),
        );

        assert_eq!(names(&listed), ["Qwen2.5-7B-Instruct-Q4_K_M.gguf"]);
    }

    #[test]
    fn the_multi_token_prediction_heads_are_left_out() {
        let catalog = catalog_with(vec![
            file("Qwen3.8-Flash-Next-Q4_K_M.gguf", 40 * GIB),
            file("MTP/mtp-Qwen3.8-Flash-Next-Q4_K_M.gguf", 3 * GIB),
        ]);

        let listed = list(
            &catalog,
            FakeSystemMemory::unknown(),
            &FakeModelDownloader::default(),
        );

        assert_eq!(names(&listed), ["Qwen3.8-Flash-Next-Q4_K_M.gguf"]);
    }

    #[test]
    fn an_unknown_repository_is_not_found() {
        let catalog = FakeModelCatalog::default();

        assert_eq!(
            list_model_files(
                &catalog,
                &FakeSystemMemory::unknown(),
                &FakeModelDownloader::default(),
                &repository()
            ),
            Err(ApplicationError::Catalog(CatalogError::RepositoryNotFound))
        );
    }
}
