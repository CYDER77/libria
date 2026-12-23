//! LibrIA llama-server adapter: runs GGUF models with llama.cpp's own HTTP
//! server, in a process of its own, behind the application's
//! [`InferenceEngine`](libria_application::ports::InferenceEngine) port.
//!
//! The process, HTTP and the server's messages stay hidden in this crate:
//! what goes wrong comes out as an
//! [`InferenceError`](libria_application::ports::InferenceError). See
//! README.md for how the server is started, watched and stopped, and
//! docs/adr/0002-gguf-engine-llama-server.md for why it was chosen.
//!
//! ```no_run
//! use std::ops::ControlFlow;
//!
//! use libria_application::ports::InferenceEngine;
//! use libria_domain::{GenerationParams, Message, ModelDescriptor, ModelFormat, Role};
//! use libria_llama_server::{LlamaServerEngine, LlamaServerSettings, ServerProgram};
//!
//! # fn main() -> Result<(), Box<dyn std::error::Error>> {
//! let program = ServerProgram {
//!     executable: "/opt/libria/engine/llama-server".into(),
//!     checksum: "the SHA-256 pinned in engines/llama-server.toml".to_owned(),
//! };
//! # struct MachineMemory;
//! # impl libria_application::ports::SystemMemory for MachineMemory {
//! #     fn total_bytes(&self) -> Option<u64> { None }
//! #     fn available_bytes(&self) -> Option<u64> { None }
//! # }
//! let settings = LlamaServerSettings::default();
//! let mut engine = LlamaServerEngine::new(program, settings, Box::new(MachineMemory));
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

mod capabilities;
mod client;
mod command;
mod description;
mod devices;
mod engine;
mod log;
mod model_file;
mod program;
mod reasoning;
mod refusal;
mod request;
mod server;
mod settings;
mod sse;
mod tied_child;

pub use description::LlamaServerDescription;
pub use engine::LlamaServerEngine;
pub use program::ServerProgram;
pub use settings::LlamaServerSettings;
