use std::num::NonZeroUsize;
use std::time::Duration;

use libria_domain::{
    AccessRefusal, ConversationMemory, FileHeader, ModelFile, ModelFormat, RemoteFile, RemoteModel,
    RemotePackage, RepositoryFacts, RepositoryId,
};

/// The port through which the application browses a catalogue of models
/// to download, such as the Hugging Face hub. Every call blocks until it
/// is done.
///
/// The catalogue only lists repositories that hold models in a format
/// LibrIA loads, GGUF or safetensors, and says which. Filtering the others
/// out is the adapter's job.
pub trait ModelCatalog {
    /// One page of the repositories whose name contains `text`, ignoring
    /// case, or of every repository when `text` is empty, in the
    /// catalogue's own order: those offering a model in `format`, or in
    /// any format LibrIA loads when it is `None`. A page holds at most
    /// `page.size` models, and may hold fewer even when more follow, since
    /// a catalogue can cap its pages: only [`Page::next`] says whether
    /// more follow. Following the cursors from the first page, with the
    /// same text and format, gives each repository once.
    fn search(
        &self,
        text: &str,
        format: Option<ModelFormat>,
        page: &PageRequest,
    ) -> Result<Page<RemoteModel>, CatalogError>;

    /// The files of `repository`, folders included, each with its size and
    /// checksum, or [`CatalogError::RepositoryNotFound`] when there is no
    /// such repository. Which of them make up a model is the domain's
    /// rule (`ModelPackage::in_repository`). A file whose checksum the
    /// catalogue does not give is left out: it may hide those of a gated
    /// repository from who may not download them (see
    /// [`Self::check_access`]).
    fn list_files(&self, repository: &RepositoryId) -> Result<Vec<ModelFile>, CatalogError>;

    /// What the catalogue says of the models of `repository`, as a search
    /// gives it, or [`CatalogError::RepositoryNotFound`] when there is no
    /// such repository.
    fn facts(&self, repository: &RepositoryId) -> Result<RepositoryFacts, CatalogError>;

    /// The repositories holding GGUF files that their publishers say are a
    /// compressed version of the model of `repository`
    /// ([`RepositoryFacts::quantized_from`]), as a search gives them, in the
    /// catalogue's own order: the first `most` of them at most. None is no
    /// error, nor is a repository the catalogue does not have.
    fn gguf_versions(
        &self,
        repository: &RepositoryId,
        most: NonZeroUsize,
    ) -> Result<Vec<RemoteModel>, CatalogError>;

    /// Checks that the user may download the files of `repository`: passes
    /// when anyone may, or when the publisher of a gated one let their
    /// account in. Fails with [`CatalogError::AccessRefused`] and the reason
    /// when they may not, and [`CatalogError::RepositoryNotFound`] when there
    /// is no such repository. A small request, to make for the one gated
    /// repository the user opened.
    fn check_access(&self, repository: &RepositoryId) -> Result<(), CatalogError>;

    /// What a conversation takes in the memory of `package`, read from the
    /// first bytes of its GGUF file or from its configuration: a small
    /// request, to make for the one repository the user opened. A fact the
    /// catalogue's adapter does not find there is not known;
    /// [`CatalogError::RepositoryNotFound`] when there is no such file.
    fn conversation_memory(
        &self,
        package: &RemotePackage,
    ) -> Result<ConversationMemory, CatalogError>;

    /// The header of `file`, a GGUF file, read from the catalogue without
    /// downloading the rest: a few megabytes, so ask it only for the one
    /// file the user chose. `None` when the header goes on past the most
    /// the catalogue's adapter reads: nothing is known of the file then.
    fn read_header(&self, file: &RemoteFile) -> Result<Option<FileHeader>, CatalogError>;
}

/// Which page of results to give.
///
/// The fields are public because it is plain data: no rule links them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PageRequest {
    /// The most results the page may hold. `NonZeroUsize` is a number the
    /// type system knows is never zero, so an empty page is never asked.
    pub size: NonZeroUsize,
    /// Where the page starts: `None` for the first page, otherwise the
    /// [`Page::next`] cursor of the page before.
    pub after: Option<PageCursor>,
}

/// One page of results, and where the next one starts.
///
/// The fields are public because it is plain data: no rule links them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Page<T> {
    /// The results on this page, in the catalogue's order.
    pub items: Vec<T>,
    /// The cursor to ask for the next page with, or `None` on the last
    /// page.
    pub next: Option<PageCursor>,
}

/// Marks where a page of results starts. Only the catalogue that made it
/// knows what it means; the application hands it back untouched.
///
/// A cursor rather than a page number, because some catalogues (the
/// Hugging Face hub among them) only page this way.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PageCursor(String);

impl PageCursor {
    /// Wraps the catalogue's own marker.
    pub fn new(marker: impl Into<String>) -> Self {
        Self(marker.into())
    }

    /// The catalogue's own marker, for the adapter that made it.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Why a catalogue could not answer. Adapters translate their library's
/// errors into these variants.
///
/// The `#[error]` texts are for logs and developers only. User-visible
/// text goes through the i18n layer, keyed on the variant.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum CatalogError {
    /// No repository has the requested id, or it is private: a catalogue
    /// asked without the user's credentials may answer both the same way.
    #[error("repository not found in the catalogue, or private")]
    RepositoryNotFound,
    /// The repository is gated, and the catalogue does not let the user read
    /// its files, for this reason.
    #[error("access to the repository was refused: {0:?}")]
    AccessRefused(AccessRefusal),
    /// The catalogue could not be reached at all: no network, its address
    /// could not be found, or nothing answered there.
    #[error("the catalogue could not be reached")]
    Offline,
    /// The catalogue was reached but did not answer in time.
    #[error("the catalogue did not answer in time")]
    TimedOut,
    /// The catalogue refuses requests for a while, because too many were
    /// made. `retry_after` is how long it asked to wait, when it said.
    #[error("too many requests to the catalogue")]
    RateLimited {
        /// How long to wait before asking again, when the catalogue said.
        retry_after: Option<Duration>,
    },
    /// The catalogue failed, or gave an answer that could not be read. The
    /// text comes from the underlying library and is meant for logs, never
    /// shown as is.
    #[error("catalogue unavailable: {0}")]
    Unavailable(String),
}
