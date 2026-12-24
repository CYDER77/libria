//! In-memory fakes of every port, for tests: they need no model, network
//! or disk. Other crates get them through the `test-support` feature.

mod accounts;
mod catalog;
mod clock;
mod download_list;
mod downloader;
mod engine;
mod engine_description;
mod ids;
mod library;
mod listener;
mod memory;
mod repository;
mod secret_store;

pub use accounts::FakeCatalogAccounts;
pub use catalog::FakeModelCatalog;
pub use clock::FakeClock;
pub use download_list::FakeDownloadList;
pub use downloader::{DownloadCall, FakeModelDownloader};
#[cfg(test)]
pub(crate) use engine::FakeEngineBench;
pub use engine::{FakeEngine, GenerateCall};
pub use engine_description::{FakeEngineDescription, gguf_abilities, gguf_chat_header};
pub use ids::FakeIdGenerator;
pub use library::FakeModelLibrary;
pub use listener::FakeReplyListener;
pub use memory::FakeSystemMemory;
pub use repository::FakeConversationRepository;
pub use secret_store::FakeSecretStore;
