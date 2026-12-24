//! LibrIA domain: the entities and business rules of the app.
//!
//! This crate is the centre of the hexagonal architecture. It performs no
//! I/O, starts no async runtime and depends on no framework, so its rules
//! can be tested in isolation and reused by any adapter.

// The domain must never need unsafe code; `forbid` cannot be overridden.
#![forbid(unsafe_code)]

mod access;
mod candidate;
mod chat_template;
mod checksum;
mod compatibility;
mod context;
mod conversation;
mod download;
mod error;
mod generation;
mod header;
mod local_model;
mod memory_fit;
mod message;
mod model;
mod model_file;
mod package;
mod quality;
mod quantization;
mod remote_model;
mod reply;
mod sampling;
mod split;
mod thinking;
mod time;
mod title;
mod verdict;

pub use access::{Access, AccessRefusal, AccessToken, CatalogAccount};
pub use candidate::{Candidate, CandidateForm};
pub use chat_template::ChatTemplate;
pub use checksum::{Checksum, GitBlobSha1, Sha256};
pub use compatibility::{EngineAbilities, ModelFacts, TemplateFact, judge, judge_header};
pub use context::{
    AttentionShape, ContextUse, ConversationMemory, SHORTEST_CONTEXT, memory_margin,
};
pub use conversation::{Conversation, ConversationId, ConversationParts};
pub use download::DownloadProgress;
pub use error::DomainError;
pub use generation::{GenerationParams, MaxTokens, ReplyChoices, Seed, Temperature, TopP};
pub use header::{FileHeader, HeaderFacts};
pub use local_model::{LocalModel, ModelOrigin};
pub use memory_fit::{MemoryFit, MemoryShortage, estimate_memory_fit, estimate_memory_needed};
pub use message::{Message, Role};
pub use model::{ModelDescriptor, ModelFormat};
pub use model_file::{ModelFile, RemoteFile};
pub use package::{ModelPackage, RemotePackage};
pub use quality::{Quality, WeightsSize};
pub use quantization::Quantization;
pub use remote_model::{CatalogTemplate, FormatFacts, RemoteModel, RepositoryFacts, RepositoryId};
pub use reply::{Interruption, Reply, ReplyPart};
pub use sampling::{ModelSettings, SamplingSetting, SamplingValue, SettingSource};
pub use split::{SplitPart, other_parts};
pub use thinking::{ReasoningEffort, ReasoningLimit, ThinkingChoice};
pub use time::Timestamp;
pub use title::Title;
pub use verdict::{Judgement, MissingFact, Reason, Verdict, Warning};
