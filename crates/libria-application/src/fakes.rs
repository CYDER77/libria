//! In-memory fakes of every port, for tests: they need no model, network
//! or disk. Other crates get them through the `test-support` feature.

mod catalog;
mod clock;
mod downloader;
mod engine;
mod ids;
mod library;
mod listener;
mod memory;
mod repository;

pub use catalog::FakeModelCatalog;
pub use clock::FakeClock;
pub use downloader::{DownloadCall, FakeModelDownloader};
pub use engine::{FakeEngine, GenerateCall};
pub use ids::FakeIdGenerator;
pub use library::FakeModelLibrary;
pub use listener::FakeReplyListener;
pub use memory::FakeSystemMemory;
pub use repository::FakeConversationRepository;
