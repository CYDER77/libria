//! LibrIA candle adapter: runs safetensors models, folders in Hugging
//! Face's layout, behind the application's
//! [`InferenceEngine`](libria_application::ports::InferenceEngine) port
//! (ADR 0001).
//!
//! candle, tokenizers and minijinja stay hidden in this crate: their errors
//! are translated into
//! [`InferenceError`](libria_application::ports::InferenceError) and none
//! of their types appear in the public API. See README.md for the
//! architectures it runs, the memory check, the threads and the GPU
//! features.
//!
//! ```no_run
//! use libria_application::ports::{Clock, InferenceEngine, NextStep, SystemMemory};
//! use libria_candle::{CandleEngine, CandleSettings};
//! use libria_domain::{
//!     GenerationParams, Message, ModelDescriptor, ModelFormat, Role, Timestamp,
//! };
//!
//! /// A computer with 32 GB of memory, half of it to spare.
//! struct Memory;
//!
//! impl SystemMemory for Memory {
//!     fn total_bytes(&self) -> Option<u64> {
//!         Some(32_000_000_000)
//!     }
//!
//!     fn available_bytes(&self) -> Option<u64> {
//!         Some(16_000_000_000)
//!     }
//! }
//!
//! /// The time it is.
//! struct Now;
//!
//! impl Clock for Now {
//!     fn now(&self) -> Timestamp {
//!         Timestamp::from_unix_millis(1_798_200_000_000)
//!     }
//! }
//!
//! # fn main() -> Result<(), Box<dyn std::error::Error>> {
//! let mut engine = CandleEngine::new(
//!     CandleSettings::default(),
//!     Box::new(Memory),
//!     Box::new(Now),
//! );
//! let model = ModelDescriptor::new(
//!     "Qwen2.5 0.5B",
//!     "/models/Qwen2.5-0.5B-Instruct",
//!     ModelFormat::Safetensors,
//! )?;
//! engine.load_model(&model)?;
//!
//! let messages = [Message::new(Role::User, "Bonjour !")?];
//! engine.generate(&messages, GenerationParams::default(), &mut |_part, chunk| {
//!     print!("{chunk}");
//!     NextStep::GoOn
//! })?;
//! # Ok(())
//! # }
//! ```

mod architecture;
mod chat_template;
mod config;
mod decoder;
mod description;
mod device;
mod engine;
mod errors;
mod families;
mod folder;
mod generation;
mod limits;
mod memory;
mod network;
mod places;
mod prompt;
mod reasoning;
mod recommended;
#[cfg(test)]
mod reference;
mod sampling;
mod settings;
mod stop_tokens;
mod text_stream;

pub use architecture::SUPPORTED_ARCHITECTURES;
pub use description::CandleDescription;
pub use engine::CandleEngine;
pub use settings::CandleSettings;
