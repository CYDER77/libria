//! The traits through which use cases reach the outside world. Adapter
//! crates implement them; the `fakes` module has an in-memory version of
//! each for tests.

mod accounts;
mod catalog;
mod clock;
mod download_list;
mod downloader;
mod engine_description;
mod ids;
mod inference;
mod library;
mod memory;
mod reply;
mod repository;
mod secret_store;

pub use accounts::CatalogAccounts;
pub use catalog::{CatalogError, ModelCatalog, Page, PageCursor, PageRequest};
pub use clock::Clock;
pub use download_list::{DownloadList, DownloadListError, SavedDownload};
pub use downloader::{
    DownloadError, DownloadListener, DownloadOutcome, DownloadedFile, ModelDownloader,
};
pub use engine_description::EngineDescription;
pub use ids::IdGenerator;
pub use inference::{
    InferenceEngine, InferenceError, NextStep, OnChunk, StopReason, ThinkingControls,
};
pub use library::{LibraryError, ModelLibrary};
pub use memory::SystemMemory;
pub use reply::ReplyListener;
pub use repository::{ConversationRepository, ConversationSummary, RepositoryError};
pub use secret_store::{SavedToken, SecretStore, SecretStoreError};
