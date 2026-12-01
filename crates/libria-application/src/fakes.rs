//! In-memory fakes of every port, for tests: they need no model, network
//! or disk. Other crates get them through the `test-support` feature.

mod clock;
mod engine;
mod ids;
mod repository;

pub use clock::FakeClock;
pub use engine::{FakeEngine, GenerateCall};
pub use ids::FakeIdGenerator;
pub use repository::FakeConversationRepository;
