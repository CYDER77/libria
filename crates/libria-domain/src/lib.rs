//! LibrIA domain: the entities and business rules of the app.
//!
//! This crate is the centre of the hexagonal architecture. It performs no
//! I/O, starts no async runtime and depends on no framework, so its rules
//! can be tested in isolation and reused by any adapter.

// The domain must never need unsafe code; `forbid` cannot be overridden.
#![forbid(unsafe_code)]

mod conversation;
mod error;
mod generation;
mod message;
mod model;

pub use conversation::{Conversation, ConversationId};
pub use error::DomainError;
pub use generation::{GenerationParams, MaxTokens, Seed, Temperature, TopP};
pub use message::{Message, Role};
pub use model::{ModelDescriptor, ModelFormat};
