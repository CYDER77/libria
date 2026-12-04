//! The [`Catalogue`]: the model catalogue as the commands reach it, to
//! search it and list a repository's files. Its calls go over the network
//! and take as long as the catalogue does, so they run on Tauri's thread
//! pool for blocking work, never on the worker's coordinator, which must
//! answer at once.

use std::num::NonZeroUsize;

use libria_application::ports::{
    ModelCatalog, ModelDownloader, PageCursor, PageRequest, SystemMemory,
};
use libria_application::use_cases;
use libria_domain::RepositoryId;

use crate::error_code::code_of;
use crate::{ErrorCode, FormatView, RepositoryFilesView, SearchPageView};

/// How many repositories a page of results holds: a screenful, give or
/// take, so the first answer comes quickly.
const PAGE_SIZE: NonZeroUsize = match NonZeroUsize::new(20) {
    Some(size) => size,
    None => NonZeroUsize::MIN,
};

/// Gives the address of a repository's page on the catalogue's site.
type PageAddress = Box<dyn Fn(&RepositoryId) -> String + Send + Sync>;

/// The catalogue, the computer's memory, and a downloader that only
/// measures the files left by earlier downloads. Shared by every command
/// (`Sync`), each call blocking until the catalogue answers.
pub struct Catalogue {
    catalog: Box<dyn ModelCatalog + Send + Sync>,
    memory: Box<dyn SystemMemory + Send + Sync>,
    downloads: Box<dyn ModelDownloader + Send + Sync>,
    page_url: PageAddress,
    supported_architectures: &'static [&'static str],
}

impl Catalogue {
    /// A catalogue searching `catalog`, telling files apart by whether
    /// they fit in `memory`, finding what earlier downloads left of them
    /// with `downloads` (on the folder the worker downloads to), naming
    /// each repository's page with `page_url`, and telling the
    /// architectures the safetensors engine runs by
    /// `supported_architectures`.
    pub fn new(
        catalog: impl ModelCatalog + Send + Sync + 'static,
        memory: impl SystemMemory + Send + Sync + 'static,
        downloads: impl ModelDownloader + Send + Sync + 'static,
        page_url: impl Fn(&RepositoryId) -> String + Send + Sync + 'static,
        supported_architectures: &'static [&'static str],
    ) -> Self {
        Self {
            catalog: Box::new(catalog),
            memory: Box::new(memory),
            downloads: Box::new(downloads),
            page_url: Box::new(page_url),
            supported_architectures,
        }
    }

    /// One page of the repositories whose name contains `text` (every one,
    /// most downloaded first, when it is blank), offering a model in
    /// `format` (in any format when `None`), starting `after` the cursor a
    /// previous page gave, or at the first one.
    pub fn search(
        &self,
        text: &str,
        format: Option<FormatView>,
        after: Option<String>,
    ) -> Result<SearchPageView, ErrorCode> {
        let request = PageRequest {
            size: PAGE_SIZE,
            after: after.map(PageCursor::new),
        };
        let format = format.map(Into::into);
        let page = use_cases::search_models(self.catalog.as_ref(), text, format, &request)
            .map_err(code_of)?;
        Ok(SearchPageView::new(
            page,
            &self.page_url,
            self.supported_architectures,
        ))
    }

    /// The files of `repository` ("owner/name"), smallest first, with
    /// whether each fits in memory and what earlier downloads left of it.
    pub fn list_files(&self, repository: &str) -> Result<RepositoryFilesView, ErrorCode> {
        let repository = RepositoryId::new(repository).map_err(ErrorCode::from)?;
        let files = use_cases::list_model_files(
            self.catalog.as_ref(),
            self.memory.as_ref(),
            self.downloads.as_ref(),
            &repository,
        )
        .map_err(code_of)?;
        Ok(RepositoryFilesView::from(&files))
    }
}

#[cfg(test)]
mod tests {
    use libria_application::fakes::{FakeModelCatalog, FakeModelDownloader, FakeSystemMemory};
    use libria_application::ports::CatalogError;
    use libria_domain::{ModelFile, ModelFormat, RemoteFile, RemoteModel, Sha256};

    use super::*;
    use crate::views::MemoryFitView;

    const GIB: u64 = 1024 * 1024 * 1024;

    fn model(id: &str) -> RemoteModel {
        RemoteModel {
            repository: RepositoryId::new(id).unwrap(),
            licence: Some("apache-2.0".to_owned()),
            downloads: 1_000,
            gated: false,
            formats: vec![ModelFormat::Gguf],
            architecture: None,
        }
    }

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

    fn page_url(repository: &RepositoryId) -> String {
        format!("https://hub.example/{}", repository.as_str())
    }

    fn catalogue_of(catalog: FakeModelCatalog, downloads: FakeModelDownloader) -> Catalogue {
        Catalogue::new(
            catalog,
            FakeSystemMemory::with_available(10 * GIB),
            downloads,
            page_url,
            &["qwen2"],
        )
    }

    /// A catalogue of 25 Qwen repositories, numbered from 0.
    fn catalogue_of_25() -> Catalogue {
        let models = (0..25)
            .map(|number| model(&format!("Qwen/Model-{number}")))
            .collect();
        catalogue_of(
            FakeModelCatalog::with_models(models),
            FakeModelDownloader::default(),
        )
    }

    #[test]
    fn a_search_gives_a_page_of_twenty_results_and_the_cursor_to_the_next() {
        let catalogue = catalogue_of_25();

        let first = catalogue.search("qwen", None, None).unwrap();
        let second = catalogue.search("qwen", None, first.next.clone()).unwrap();

        assert_eq!(first.models.len(), 20);
        assert_eq!(first.models[0].repository, "Qwen/Model-0");
        assert_eq!(first.models[0].page_url, "https://hub.example/Qwen/Model-0");
        assert_eq!(second.models.len(), 5);
        assert_eq!(second.models[0].repository, "Qwen/Model-20");
        assert_eq!(second.next, None);
    }

    #[test]
    fn a_search_in_one_format_gives_the_repositories_offering_it_and_their_architecture() {
        let mut safetensors = model("Qwen/Qwen2.5-0.5B-Instruct");
        safetensors.formats = vec![ModelFormat::Safetensors];
        safetensors.architecture = Some("qwen2".to_owned());
        let mut unsupported = model("state-spaces/mamba-130m");
        unsupported.formats = vec![ModelFormat::Safetensors];
        unsupported.architecture = Some("mamba".to_owned());
        let catalogue = catalogue_of(
            FakeModelCatalog::with_models(vec![
                model("Qwen/Qwen2.5-0.5B-Instruct-GGUF"),
                safetensors,
                unsupported,
            ]),
            FakeModelDownloader::default(),
        );

        let page = catalogue
            .search("", Some(FormatView::Safetensors), None)
            .unwrap();

        let found: Vec<_> = page
            .models
            .iter()
            .map(|model| (model.repository.as_str(), model.architecture_supported))
            .collect();
        assert_eq!(
            found,
            [
                ("Qwen/Qwen2.5-0.5B-Instruct", Some(true)),
                ("state-spaces/mamba-130m", Some(false)),
            ]
        );
    }

    #[test]
    fn a_repository_s_files_say_whether_they_fit_and_what_was_left_of_them() {
        let partial = file("small-q4_k_m.gguf", 4 * GIB);
        let downloads = FakeModelDownloader::default().with_partial_file(
            &RemoteFile {
                repository: repository(),
                file: partial.clone(),
            },
            GIB,
        );
        let catalog = FakeModelCatalog::default().with_files(
            repository(),
            vec![file("large-f16.gguf", 15 * GIB), partial],
        );

        let listed = catalogue_of(catalog, downloads)
            .list_files("Qwen/Qwen2.5-7B-Instruct-GGUF")
            .unwrap();

        assert_eq!(listed.available_memory, Some(10 * GIB));
        let summary: Vec<_> = listed
            .files
            .iter()
            .map(|file| (file.name.as_str(), file.memory_fit, file.partial_bytes))
            .collect();
        assert_eq!(
            summary,
            [
                ("small-q4_k_m.gguf", Some(MemoryFitView::Fits), GIB),
                ("large-f16.gguf", Some(MemoryFitView::TooLarge), 0),
            ]
        );
    }

    #[test]
    fn a_catalogue_out_of_reach_is_reported_as_offline() {
        let catalogue = catalogue_of(
            FakeModelCatalog::failing(CatalogError::Offline),
            FakeModelDownloader::default(),
        );

        assert_eq!(catalogue.search("", None, None), Err(ErrorCode::Offline));
        assert_eq!(
            catalogue.list_files("Qwen/Qwen2.5-7B-Instruct-GGUF"),
            Err(ErrorCode::Offline)
        );
    }

    #[test]
    fn a_repository_the_catalogue_does_not_have_is_not_found() {
        let catalogue = catalogue_of_25();

        assert_eq!(
            catalogue.list_files("Qwen/Missing"),
            Err(ErrorCode::RepositoryNotFound)
        );
        assert_eq!(
            catalogue.list_files("not a repository"),
            Err(ErrorCode::RepositoryNotFound)
        );
    }
}
