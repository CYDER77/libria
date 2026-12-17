//! LibrIA llama.cpp adapter: runs GGUF models behind the application's
//! [`InferenceEngine`](libria_application::ports::InferenceEngine) port.
//!
//! llama-cpp-2 stays hidden in this crate: its errors are translated into
//! [`InferenceError`](libria_application::ports::InferenceError) and none of
//! its types appear in the public API. See README.md for the build
//! prerequisites and the GPU features.
//!
//! ```no_run
//! use std::ops::ControlFlow;
//!
//! use libria_application::ports::InferenceEngine;
//! use libria_domain::{GenerationParams, Message, ModelDescriptor, ModelFormat, Role};
//! use libria_llama::{LlamaEngine, LlamaSettings};
//!
//! # fn main() -> Result<(), Box<dyn std::error::Error>> {
//! let mut engine = LlamaEngine::new(LlamaSettings::default());
//! let model = ModelDescriptor::new("Qwen", "/models/qwen.gguf", ModelFormat::Gguf)?;
//! engine.load_model(&model)?;
//!
//! let messages = [Message::new(Role::User, "Bonjour !")?];
//! engine.generate(&messages, GenerationParams::default(), &mut |chunk: &str| {
//!     print!("{chunk}");
//!     ControlFlow::Continue(())
//! })?;
//! # Ok(())
//! # }
//! ```

mod architecture;
mod backend;
mod chat;
mod description;
mod engine;
mod errors;
mod generation;
mod gguf_header;
mod limits;
mod model_file;
mod settings;
#[cfg(test)]
mod test_dependencies;
#[cfg(test)]
mod test_files;
mod utf8;

pub use architecture::{NOT_CHAT_ARCHITECTURES, SUPPORTED_ARCHITECTURES};
pub use description::LlamaDescription;
pub use engine::LlamaEngine;
pub use settings::LlamaSettings;
