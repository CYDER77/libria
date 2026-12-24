use libria_domain::{
    GenerationParams, Message, ModelDescriptor, ModelSettings, Reason, ReasoningEffort, ReplyPart,
};

/// What hears a reply as an engine writes it: each piece of text with the
/// part of the reply it belongs to, never empty. Its answer says what the
/// engine does next.
pub type OnChunk<'a> = dyn FnMut(ReplyPart, &str) -> NextStep + 'a;

/// What an engine does once it has handed over a piece of a reply.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NextStep {
    /// Writes the next piece.
    GoOn,
    /// Has the model stop thinking and answer with what it has thought so
    /// far. A piece or two of reasoning may still come. Asked for again, or
    /// while the model answers, or of a model that cannot be asked (see
    /// [`ThinkingControls::can_be_ended`]), it is the same as `GoOn`.
    EndReasoning,
    /// Stops writing: this was the last piece.
    Stop,
}

/// Why an engine stopped writing a reply that did not fail.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StopReason {
    /// The model had said everything.
    Finished,
    /// The reply has as many tokens as [`GenerationParams::max_tokens`]
    /// allows.
    MaxTokens,
    /// The conversation and the reply fill the context window, of this many
    /// tokens.
    FullContext(u32),
    /// It was told to ([`NextStep::Stop`]).
    Cancelled,
}

/// What can be asked of a model that thinks before it answers. The default
/// is nothing: the model does not think, or does as it always does.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ThinkingControls {
    /// Whether [`ThinkingChoice::enabled`](libria_domain::ThinkingChoice::enabled) is obeyed.
    pub can_be_turned_off: bool,
    /// Whether [`NextStep::EndReasoning`] and [`ThinkingChoice::limit`](libria_domain::ThinkingChoice::limit) are.
    pub can_be_ended: bool,
    /// The levels of [`ThinkingChoice::effort`](libria_domain::ThinkingChoice::effort) the model knows, the easiest
    /// first; none when it knows no level.
    pub efforts: Vec<ReasoningEffort>,
}

/// The port through which the application drives a language model,
/// whatever library runs it. Every call blocks until it is done.
///
/// Methods take `&mut self` because an engine holds the loaded model and
/// runs one generation at a time. Deciding which thread drives the engine
/// is the caller's job, not this port's: the desktop app gives it to a
/// thread of its own, which only loads models and writes replies.
pub trait InferenceEngine {
    /// Refuses `model` when the engine can tell, without loading it, that it
    /// cannot run it. Changes nothing: the model loaded stays loaded. An
    /// engine that finds nothing against the model may still fail to load
    /// it.
    ///
    /// `freed_bytes` is the memory others will have given back by the time
    /// the model loads, to count as free. The model this engine holds makes
    /// room too, which it counts itself.
    fn check_model(&self, model: &ModelDescriptor, freed_bytes: u64) -> Result<(), InferenceError>;

    /// Loads the model that later replies will use, in place of any model
    /// loaded before. What [`Self::check_model`] refuses is refused here
    /// too, and leaves the model loaded before as it is; a failure past
    /// that point may leave none.
    fn load_model(&mut self, model: &ModelDescriptor) -> Result<(), InferenceError>;

    /// Frees the model loaded, if any, so that it no longer takes memory;
    /// replies are refused until another one loads. Unloading with no
    /// model loaded does nothing. This lets several engines share the
    /// machine with one model in memory at a time.
    fn unload_model(&mut self);

    /// About how much memory the model loaded takes, in bytes, which
    /// unloading it gives back; 0 when no model is loaded.
    fn held_bytes(&self) -> u64;

    /// The model that replies would use now, or `None` when no model is
    /// loaded. After a failed load this says which model, if any, is still
    /// in memory.
    fn loaded_model(&self) -> Option<&ModelDescriptor>;

    /// What can be asked of the model loaded about its thinking; nothing
    /// when no model is loaded.
    fn thinking_controls(&self) -> ThinkingControls;

    /// How the model loaded runs: the context window the engine opened for
    /// it, and the sampling it uses when the user chose none; `None` when no
    /// model is loaded.
    fn settings(&self) -> Option<ModelSettings>;

    /// How many tokens the model loaded reads to write the reply that
    /// follows `messages`, laid out by its chat template as
    /// [`Self::generate`] would with the same `params`. A conversation too
    /// long for the context window is counted too: that is what tells how
    /// much too long it is.
    fn count_tokens(
        &mut self,
        messages: &[Message],
        params: GenerationParams,
    ) -> Result<u32, InferenceError>;

    /// Writes the reply that follows `messages` (system prompt first, if
    /// any), handing each piece of text to `on_chunk` as soon as it exists,
    /// and returns why it stopped. When the last message is a reply of the
    /// model, goes on with that one, and hands over only what follows.
    ///
    /// Earlier replies come with their reasoning. The engine gives it to a
    /// model whose chat template reads it again, unless the context window
    /// would then lack room for the reply; the others read the answers
    /// alone.
    ///
    /// Being told to stop is a normal end, not an error: this is how the
    /// user cancels a reply, between two chunks.
    // `on_chunk` is a trait object rather than a generic parameter: a
    // generic method would stop the trait from being used as
    // `dyn InferenceEngine`, and the app picks its engine at run time.
    fn generate(
        &mut self,
        messages: &[Message],
        params: GenerationParams,
        on_chunk: &mut OnChunk<'_>,
    ) -> Result<StopReason, InferenceError>;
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
    /// The model cannot be run, for this reason: one of the list the
    /// catalogue and the import give too.
    #[error("the model cannot be run: {reason:?}")]
    Unusable {
        /// Why.
        reason: Reason,
        /// What the engine said when it failed to load the model, for bug
        /// reports, or `None` when the model was refused before that.
        details: Option<String>,
    },
    /// A reply was asked for before any model was loaded.
    #[error("no model is loaded")]
    NoModelLoaded,
    /// The conversation is longer than the model's context window.
    #[error("conversation is longer than the model's context window")]
    ContextTooLong,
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

impl InferenceError {
    /// What the engine said of its failure, in its own words: technical, for
    /// logs and bug reports.
    pub fn details(&self) -> Option<&str> {
        match self {
            Self::Unusable { details, .. } => details.as_deref(),
            Self::EngineCrashed(details)
            | Self::EngineTimedOut(details)
            | Self::EngineFailure(details) => Some(details),
            Self::ModelNotFound
            | Self::UnsupportedFormat
            | Self::NoModelLoaded
            | Self::ContextTooLong => None,
        }
    }
}

/// A model refused before the engine tried to load it.
impl From<Reason> for InferenceError {
    fn from(reason: Reason) -> Self {
        Self::Unusable {
            reason,
            details: None,
        }
    }
}
