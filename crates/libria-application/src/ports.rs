//! The traits through which use cases reach the outside world. Adapter
//! crates implement them; the `fakes` module has an in-memory version of
//! each for tests.

mod inference;

pub use inference::{InferenceEngine, InferenceError};
