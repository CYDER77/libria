use std::ops::ControlFlow;

use libria_domain::{GenerationParams, Message, ModelDescriptor};

/// The port through which the application drives a language model,
/// whatever library runs it. Every call blocks until it is done.
///
/// Methods take `&mut self` because an engine holds the loaded model and
/// runs one generation at a time. Deciding which thread drives the engine
/// is the caller's job, not this port's: the desktop app gives it to a
/// thread of its own, which only loads models and writes replies.
pub trait InferenceEngine {
    /// Loads the model that later replies will use, in place of any model
    /// loaded before.
    fn load_model(&mut self, model: &ModelDescriptor) -> Result<(), InferenceError>;

    /// Frees the model loaded, if any, so that it no longer takes memory;
    /// replies are refused until another one loads. Unloading with no
    /// model loaded does nothing. This lets several engines share the
    /// machine with one model in memory at a time.
    fn unload_model(&mut self);

    /// The model that replies would use now, or `None` when no model is
    /// loaded. After a failed load this says which model, if any, is still
    /// in memory.
    fn loaded_model(&self) -> Option<&ModelDescriptor>;

    /// Writes the reply that follows `messages` (system prompt first, if
    /// any), handing each piece of text to `on_chunk` as soon as it exists.
    ///
    /// The engine stops as soon as `on_chunk` returns `Break`, and then
    /// returns `Ok`: being stopped is a normal end, not an error. This is
    /// how the user cancels a reply, between two chunks.
    // `on_chunk` is a trait object rather than a generic parameter: a
    // generic method would stop the trait from being used as
    // `dyn InferenceEngine`, and the app picks its engine at run time.
    fn generate(
        &mut self,
        messages: &[Message],
        params: GenerationParams,
        on_chunk: &mut dyn FnMut(&str) -> ControlFlow<()>,
    ) -> Result<(), InferenceError>;
}

/// Why an inference engine could not do what was asked. Adapters translate
/// their library's errors into these variants.
///
/// The `#[error]` texts are for logs and developers only. User-visible
/// text goes through the i18n layer, keyed on the variant.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum InferenceError {
    /// The model file does not exist or cannot be read.
    #[error("model file not found or not readable")]
    ModelNotFound,
    /// The model is in a format this engine does not run (for the engine
    /// registry: one no engine of it runs), or its file is not in the
    /// format it claims.
    #[error("model format not supported by this engine")]
    UnsupportedFormat,
    /// The model file holds only part of a model, not all its layers: a
    /// multi-token prediction head, for example, which only speeds up the
    /// model it goes with. It cannot write a reply on its own.
    #[error("the model file holds only part of a model")]
    IncompleteModel,
    /// The file goes with a model, such as a vision projector, which only
    /// lets the model it goes with see images. It cannot chat on its own.
    #[error("the file goes with a model and is none itself")]
    CompanionFile,
    /// The file holds a model of another kind than chat models: one that
    /// turns texts into numbers, speaks, draws, drafts for another model...
    /// Holds its architecture as the file names it.
    #[error("the architecture {0:?} is not that of a chat model")]
    NotChatModel(String),
    /// The model is a folder that lacks a file it needs. Holds the file's
    /// name within the folder, such as `tokenizer.json` or one part of
    /// the weights, so that the user can be told which one.
    #[error("the model folder lacks {0}")]
    MissingModelFile(String),
    /// The model's architecture, the family of networks it belongs to, is
    /// not one this engine runs. Holds its name as the model states it,
    /// such as `qwen2` or `mamba`.
    #[error("model architecture {0:?} not supported by this engine")]
    UnsupportedArchitecture(String),
    /// The model needs more memory than the computer has to spare, so it
    /// was not loaded: trying would push everything else out to disk and
    /// freeze the computer. Both counts are in bytes, the need estimated.
    #[error("the model needs {needed_bytes} bytes of memory, {available_bytes} are free")]
    NotEnoughMemory {
        /// What loading the model and writing a reply would take.
        needed_bytes: u64,
        /// What the computer had to spare when the model was to load.
        available_bytes: u64,
    },
    /// A reply was asked for before any model was loaded.
    #[error("no model is loaded")]
    NoModelLoaded,
    /// The conversation is longer than the model's context window.
    #[error("conversation is longer than the model's context window")]
    ContextTooLong,
    /// The model file carries no chat template, so the engine cannot lay
    /// out the conversation the way the model was trained to read it. This
    /// is usually a base model rather than a chat (instruct) model.
    #[error("the model file has no chat template")]
    MissingChatTemplate,
    /// The model file carries a chat template that this engine cannot
    /// apply.
    #[error("the model's chat template is not supported by this engine")]
    UnsupportedChatTemplate,
    /// The engine ended on its own while it loaded a model or wrote a reply,
    /// or since the last one: it runs in a process apart from the app, which
    /// goes on. No model is loaded any more. The text says how it ended, for
    /// logs.
    #[error("the inference engine crashed: {0}")]
    EngineCrashed(String),
    /// The engine did not get ready, or stopped answering, in the time it
    /// was given, so it was stopped. No model is loaded any more. The text
    /// says what was waited for, for logs.
    #[error("the inference engine did not answer in time: {0}")]
    EngineTimedOut(String),
    /// Any other failure of the engine. The text comes from the underlying
    /// library and is meant for logs, never shown as is.
    #[error("inference engine failure: {0}")]
    EngineFailure(String),
}
