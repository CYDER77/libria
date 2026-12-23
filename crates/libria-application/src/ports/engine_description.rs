use libria_domain::{ChatTemplate, EngineAbilities};

/// The port through which the application learns what an inference
/// engine can run, before any model is loaded: to judge a model of the
/// catalogue before it is downloaded, or one of the library before it is
/// loaded. Every call answers at once, without a model nor the network.
///
/// Separate from [`InferenceEngine`](crate::ports::InferenceEngine): that
/// one lives on the thread that runs models, while this one is asked from
/// anywhere, and costs nothing to build.
pub trait EngineDescription {
    /// What the engine runs, as plain data: its format, its name and
    /// version, the architectures it knows, the types of numbers and the
    /// compressions it reads.
    fn abilities(&self) -> EngineAbilities;

    /// Whether the engine can lay out a conversation with `template`, as it
    /// would when the model loads: a model whose template it refuses is
    /// refused at load. `None` when the template could not be tried, because
    /// the engine is not installed or did not answer in time: that says
    /// nothing against the template.
    fn accepts_chat_template(&self, template: &ChatTemplate) -> Option<bool>;
}
