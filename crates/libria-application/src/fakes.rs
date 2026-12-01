//! In-memory fakes of every port, for tests: they need no model, network
//! or disk. Other crates get them through the `test-support` feature.

mod engine;

pub use engine::{FakeEngine, GenerateCall};
