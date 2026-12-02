//! In-memory fakes of every port, for tests: they need no model, network
//! or disk. Other crates get them through the `test-support` feature.

mod clock;
mod engine;
mod ids;
mod listener;
mod repository;

pub use clock::FakeClock;
pub use engine::{FakeEngine, GenerateCall};
pub use ids::FakeIdGenerator;
pub use listener::FakeReplyListener;
pub use repository::FakeConversationRepository;
