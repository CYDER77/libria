//! The traits through which use cases reach the outside world. Adapter
//! crates implement them; the `fakes` module has an in-memory version of
//! each for tests.

mod clock;
mod ids;
mod inference;
mod reply;
mod repository;

pub use clock::Clock;
pub use ids::IdGenerator;
pub use inference::{InferenceEngine, InferenceError};
pub use reply::ReplyListener;
pub use repository::{ConversationRepository, ConversationSummary, RepositoryError};
