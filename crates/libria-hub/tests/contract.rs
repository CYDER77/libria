//! The `ModelCatalog` and `ModelDownloader` contracts, run against the
//! Hugging Face adapters reading a fake hub on this machine: the very
//! rules the in-memory fakes follow, so the two cannot drift apart. No
//! network is needed.

// Clippy treats only `#[test]` functions as test code, not the helpers
// below; but this whole file is tests, where failing loudly is the point.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod support;

use std::num::NonZeroUsize;
use std::path::PathBuf;

use libria_application::contract::model_catalog::CatalogContent;
use libria_application::contract::model_downloader::ServedFile;
use libria_application::ports::{
    CatalogError, DownloadError, DownloadListener, DownloadOutcome, ModelCatalog, ModelDownloader,
    Page, PageRequest,
};
use libria_domain::{
    ConversationMemory, FileHeader, ModelFile, ModelFormat, RemoteFile, RemoteModel, RemotePackage,
    RepositoryFacts, RepositoryId, Timestamp,
};
use libria_hub::{HubCatalog, HubClient, HubDownloader};
use support::FakeHub;
use tempfile::TempDir;

/// The Hugging Face catalogue, reading a fake hub that holds the content
/// of a rule.
struct ServedCatalog {
    catalog: HubCatalog,
    _hub: FakeHub,
}

fn catalog_holding(content: CatalogContent) -> ServedCatalog {
    let hub = FakeHub::start().with_catalog(&content);
    let client = HubClient::new(&support::options(&hub.endpoint())).unwrap();
    ServedCatalog {
        catalog: HubCatalog::new(client),
        _hub: hub,
    }
}

impl ModelCatalog for ServedCatalog {
    fn search(
        &self,
        text: &str,
        format: Option<ModelFormat>,
        page: &PageRequest,
    ) -> Result<Page<RemoteModel>, CatalogError> {
        self.catalog.search(text, format, page)
    }

    fn list_files(&self, repository: &RepositoryId) -> Result<Vec<ModelFile>, CatalogError> {
        self.catalog.list_files(repository)
    }

    fn facts(&self, repository: &RepositoryId) -> Result<RepositoryFacts, CatalogError> {
        self.catalog.facts(repository)
    }

    fn gguf_versions(
        &self,
        repository: &RepositoryId,
        most: NonZeroUsize,
    ) -> Result<Vec<RemoteModel>, CatalogError> {
        self.catalog.gguf_versions(repository, most)
    }

    fn check_access(&self, repository: &RepositoryId) -> Result<(), CatalogError> {
        self.catalog.check_access(repository)
    }

    fn conversation_memory(
        &self,
        package: &RemotePackage,
    ) -> Result<ConversationMemory, CatalogError> {
        self.catalog.conversation_memory(package)
    }

    fn read_header(&self, file: &RemoteFile) -> Result<Option<FileHeader>, CatalogError> {
        self.catalog.read_header(file)
    }
}

/// The Hugging Face downloader, fetching the files of a rule from a fake
/// hub into a models folder of its own, removed afterwards.
struct ServedDownloader {
    downloader: HubDownloader,
    _hub: FakeHub,
    _folder: TempDir,
}

fn downloader_serving(files: Vec<ServedFile>) -> ServedDownloader {
    let hub = FakeHub::start().serving(&files);
    let client = HubClient::new(&support::options(&hub.endpoint())).unwrap();
    let folder = TempDir::new().unwrap();
    ServedDownloader {
        downloader: HubDownloader::new(client, folder.path().join("models")),
        _hub: hub,
        _folder: folder,
    }
}

impl ModelDownloader for ServedDownloader {
    fn available_space(&self) -> Result<u64, DownloadError> {
        self.downloader.available_space()
    }

    fn bytes_on_disk(&self, file: &RemoteFile) -> Result<u64, DownloadError> {
        self.downloader.bytes_on_disk(file)
    }

    fn download(
        &mut self,
        file: &RemoteFile,
        listener: &mut dyn DownloadListener,
    ) -> Result<DownloadOutcome, DownloadError> {
        self.downloader.download(file, listener)
    }

    fn discard(&mut self, file: &RemoteFile) -> Result<(), DownloadError> {
        self.downloader.discard(file)
    }

    fn discard_partials_written_before(
        &mut self,
        cutoff: Timestamp,
    ) -> Result<Vec<PathBuf>, DownloadError> {
        self.downloader.discard_partials_written_before(cutoff)
    }
}

mod catalog {
    libria_application::model_catalog_contract!(super::catalog_holding);
}

mod downloader {
    libria_application::model_downloader_contract!(super::downloader_serving);
}
