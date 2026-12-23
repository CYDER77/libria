use std::cell::Cell;
use std::ops::ControlFlow;
use std::path::{Path, PathBuf};

use libria_domain::{GenerationParams, Message, ModelDescriptor, ModelFormat};

use crate::ports::{InferenceEngine, InferenceError};

/// An inference engine that replies with scripted chunks, can be told to
/// fail, and records every call, so use cases can be tested without a model.
///
/// By default it loads any model and replies at any length; each `with`
/// or `-ing` method makes it stricter, as a real engine is.
#[derive(Debug, Default)]
pub struct FakeEngine {
    chunks: Vec<String>,
    echo: bool,
    generate_failure: Option<InferenceError>,
    load_failure: Option<InferenceError>,
    refused_paths: Vec<(PathBuf, InferenceError)>,
    format: Option<ModelFormat>,
    context_window: Option<usize>,
    requires_loaded_model: bool,
    loaded_model: Option<ModelDescriptor>,
    model_bytes: u64,
    freed_bytes: Cell<Option<u64>>,
    load_calls: Vec<ModelDescriptor>,
    generate_calls: Vec<GenerateCall>,
}

/// What the engine was asked in one call to `generate`.
#[derive(Debug, Clone, PartialEq)]
pub struct GenerateCall {
    /// The conversation the reply had to follow.
    pub messages: Vec<Message>,
    /// The settings the reply had to use.
    pub params: GenerationParams,
}

impl FakeEngine {
    /// An engine whose every reply is made of these chunks, in this order.
    pub fn replying(chunks: &[&str]) -> Self {
        Self {
            chunks: chunks.iter().map(|chunk| chunk.to_string()).collect(),
            ..Self::default()
        }
    }

    /// An engine whose every reply repeats the last message it is given,
    /// one word per chunk (each word keeps the space after it), so that each
    /// conversation gets a reply of its own.
    pub fn echoing() -> Self {
        Self {
            echo: true,
            ..Self::default()
        }
    }

    /// The same engine, but each generation fails with `error` once all its
    /// chunks are handed over (at once when it has none).
    pub fn then_failing(self, error: InferenceError) -> Self {
        Self {
            generate_failure: Some(error),
            ..self
        }
    }

    /// The same engine, but it refuses to reply with
    /// [`InferenceError::NoModelLoaded`] until a model has loaded
    /// successfully, like a real engine does.
    pub fn requiring_a_loaded_model(self) -> Self {
        Self {
            requires_loaded_model: true,
            ..self
        }
    }

    /// An engine that fails to load any model with `error`.
    pub fn failing_to_load(error: InferenceError) -> Self {
        Self {
            load_failure: Some(error),
            ..Self::default()
        }
    }

    /// The same engine, but it refuses the model at `path` with `error`,
    /// as a check before loading would: the model loaded stays loaded.
    pub fn refusing_to_load(mut self, path: &Path, error: InferenceError) -> Self {
        self.refused_paths.push((path.to_owned(), error));
        self
    }

    /// The same engine, but it runs only models in `format`, and refuses
    /// the others with [`InferenceError::UnsupportedFormat`], keeping the
    /// model loaded.
    pub fn running_only(self, format: ModelFormat) -> Self {
        Self {
            format: Some(format),
            ..self
        }
    }

    /// The same engine, but its context window holds `words` words: a
    /// conversation of more words is refused with
    /// [`InferenceError::ContextTooLong`].
    pub fn with_context_window(self, words: usize) -> Self {
        Self {
            context_window: Some(words),
            ..self
        }
    }

    /// The same engine, whose loaded model takes `bytes` of memory.
    pub fn holding(self, bytes: u64) -> Self {
        Self {
            model_bytes: bytes,
            ..self
        }
    }

    /// The memory it was last told others would free, when it was asked to
    /// check a model.
    pub fn freed_bytes(&self) -> Option<u64> {
        self.freed_bytes.get()
    }

    /// Every model it was asked to load, oldest first.
    pub fn load_calls(&self) -> &[ModelDescriptor] {
        &self.load_calls
    }

    /// Every generation it was asked for, oldest first.
    pub fn generate_calls(&self) -> &[GenerateCall] {
        &self.generate_calls
    }
}

impl FakeEngine {
    /// Why `model` is refused before loading, if it is.
    fn refusal_of(&self, model: &ModelDescriptor) -> Option<InferenceError> {
        if self.format.is_some_and(|format| format != model.format()) {
            return Some(InferenceError::UnsupportedFormat);
        }
        self.refused_paths
            .iter()
            .find(|(path, _)| path == model.path())
            .map(|(_, error)| error.clone())
    }

    /// Whether `messages` hold more words than the context window.
    fn overflows_context(&self, messages: &[Message]) -> bool {
        let words: usize = messages
            .iter()
            .map(|message| message.text().split_whitespace().count())
            .sum();
        self.context_window.is_some_and(|window| words > window)
    }

    /// The chunks of the reply that follows `messages`.
    fn reply_to(&self, messages: &[Message]) -> Vec<String> {
        if !self.echo {
            return self.chunks.clone();
        }
        let last = messages.last().map(Message::text).unwrap_or_default();
        last.split_inclusive(' ').map(str::to_owned).collect()
    }
}

impl InferenceEngine for FakeEngine {
    fn check_model(&self, model: &ModelDescriptor, freed_bytes: u64) -> Result<(), InferenceError> {
        self.freed_bytes.set(Some(freed_bytes));
        self.refusal_of(model).map_or(Ok(()), Err)
    }

    fn held_bytes(&self) -> u64 {
        self.loaded_model.as_ref().map_or(0, |_| self.model_bytes)
    }

    fn load_model(&mut self, model: &ModelDescriptor) -> Result<(), InferenceError> {
        self.load_calls.push(model.clone());
        if let Some(refusal) = self.refusal_of(model) {
            return Err(refusal);
        }
        match &self.load_failure {
            Some(error) => {
                self.loaded_model = None;
                Err(error.clone())
            }
            None => {
                self.loaded_model = Some(model.clone());
                Ok(())
            }
        }
    }

    fn unload_model(&mut self) {
        self.loaded_model = None;
    }

    fn loaded_model(&self) -> Option<&ModelDescriptor> {
        self.loaded_model.as_ref()
    }

    fn generate(
        &mut self,
        messages: &[Message],
        params: GenerationParams,
        on_chunk: &mut dyn FnMut(&str) -> ControlFlow<()>,
    ) -> Result<(), InferenceError> {
        self.generate_calls.push(GenerateCall {
            messages: messages.to_vec(),
            params,
        });
        if self.requires_loaded_model && self.loaded_model.is_none() {
            return Err(InferenceError::NoModelLoaded);
        }
        if self.overflows_context(messages) {
            return Err(InferenceError::ContextTooLong);
        }
        // A real engine writes at most one chunk per token.
        let most_chunks = usize::try_from(params.max_tokens.value()).unwrap_or(usize::MAX);
        for chunk in self.reply_to(messages).iter().take(most_chunks) {
            if on_chunk(chunk).is_break() {
                return Ok(());
            }
        }
        match &self.generate_failure {
            Some(error) => Err(error.clone()),
            None => Ok(()),
        }
    }
}

/// The bench on which the fake engine runs the engine contract: it runs
/// GGUF models, knows two it cannot load, and answers in French in eleven
/// chunks. The engine registry runs the contract on it too.
#[cfg(test)]
pub(crate) struct FakeEngineBench;

#[cfg(test)]
impl FakeEngineBench {
    fn gguf(path: &str) -> ModelDescriptor {
        ModelDescriptor::new("Fake model", path, ModelFormat::Gguf).unwrap()
    }
}

#[cfg(test)]
impl crate::contract::inference_engine::EngineBench for FakeEngineBench {
    type Engine = FakeEngine;

    fn engine(&mut self) -> FakeEngine {
        use crate::contract::inference_engine::CONTEXT_WINDOW_TOKENS;

        FakeEngine::replying(&[
            "La ",
            "capitale ",
            "de ",
            "la ",
            "France ",
            "est ",
            "Paris, ",
            "célèbre ",
            "pour ",
            "sa ",
            "tour.",
        ])
        .requiring_a_loaded_model()
        .running_only(ModelFormat::Gguf)
        .holding(1_000)
        .with_context_window(CONTEXT_WINDOW_TOKENS as usize)
        .refusing_to_load(self.missing_model().path(), InferenceError::ModelNotFound)
        .refusing_to_load(
            self.damaged_model().path(),
            InferenceError::EngineFailure("damaged".to_owned()),
        )
    }

    fn chat_model(&mut self) -> ModelDescriptor {
        Self::gguf("/models/chat.gguf")
    }

    fn missing_model(&mut self) -> ModelDescriptor {
        Self::gguf("/models/missing.gguf")
    }

    fn damaged_model(&mut self) -> ModelDescriptor {
        Self::gguf("/models/damaged.gguf")
    }

    fn foreign_model(&mut self) -> ModelDescriptor {
        ModelDescriptor::new("Fake folder", "/models/qwen", ModelFormat::Safetensors).unwrap()
    }
}

#[cfg(test)]
mod tests {
    use libria_domain::{MaxTokens, ModelFormat, Role};

    use super::*;

    // The rules every engine follows, llama.cpp's included.
    mod contract {
        crate::inference_engine_contract!(|| crate::fakes::FakeEngineBench);
    }

    fn some_model() -> ModelDescriptor {
        ModelDescriptor::new("Tiny", "/models/tiny.gguf", ModelFormat::Gguf).unwrap()
    }

    #[test]
    fn it_hands_over_its_scripted_chunks_in_order() {
        let mut engine = FakeEngine::replying(&["Hel", "lo", "!"]);
        let mut received = Vec::new();

        let result = engine.generate(&[], GenerationParams::default(), &mut |chunk: &str| {
            received.push(chunk.to_owned());
            ControlFlow::Continue(())
        });

        assert_eq!(result, Ok(()));
        assert_eq!(received, ["Hel", "lo", "!"]);
    }

    #[test]
    fn when_echoing_it_repeats_the_last_message_one_word_at_a_time() {
        let mut engine = FakeEngine::echoing();
        let messages = [
            Message::new(Role::User, "First").unwrap(),
            Message::new(Role::Assistant, "Ignored").unwrap(),
            Message::new(Role::User, "Hello there, model").unwrap(),
        ];
        let mut received = Vec::new();

        let result = engine.generate(
            &messages,
            GenerationParams::default(),
            &mut |chunk: &str| {
                received.push(chunk.to_owned());
                ControlFlow::Continue(())
            },
        );

        assert_eq!(result, Ok(()));
        assert_eq!(received, ["Hello ", "there, ", "model"]);
    }

    #[test]
    fn it_stops_as_soon_as_the_sink_says_break() {
        let mut engine = FakeEngine::replying(&["Once", " upon", " a time"]);
        let mut received = Vec::new();

        let result = engine.generate(&[], GenerationParams::default(), &mut |chunk: &str| {
            received.push(chunk.to_owned());
            if received.len() == 2 {
                ControlFlow::Break(())
            } else {
                ControlFlow::Continue(())
            }
        });

        assert_eq!(result, Ok(()));
        assert_eq!(received, ["Once", " upon"]);
    }

    #[test]
    fn it_fails_after_its_chunks_when_told_to() {
        let mut engine =
            FakeEngine::replying(&["Hel"]).then_failing(InferenceError::ContextTooLong);
        let mut received = Vec::new();

        let result = engine.generate(&[], GenerationParams::default(), &mut |chunk: &str| {
            received.push(chunk.to_owned());
            ControlFlow::Continue(())
        });

        assert_eq!(result, Err(InferenceError::ContextTooLong));
        assert_eq!(received, ["Hel"]);
    }

    #[test]
    fn it_fails_to_load_when_told_to() {
        let mut engine = FakeEngine::failing_to_load(InferenceError::ModelNotFound);

        assert_eq!(
            engine.load_model(&some_model()),
            Err(InferenceError::ModelNotFound)
        );
    }

    #[test]
    fn when_told_to_it_refuses_to_reply_until_a_model_is_loaded() {
        let mut engine = FakeEngine::replying(&["Hi"]).requiring_a_loaded_model();
        let mut received = Vec::new();
        let mut collect = |chunk: &str| {
            received.push(chunk.to_owned());
            ControlFlow::Continue(())
        };

        let before_loading = engine.generate(&[], GenerationParams::default(), &mut collect);
        engine.load_model(&some_model()).unwrap();
        let after_loading = engine.generate(&[], GenerationParams::default(), &mut collect);

        assert_eq!(before_loading, Err(InferenceError::NoModelLoaded));
        assert_eq!(after_loading, Ok(()));
        assert_eq!(received, ["Hi"]);
    }

    #[test]
    fn when_told_to_it_still_refuses_to_reply_after_a_failed_load() {
        let mut engine =
            FakeEngine::failing_to_load(InferenceError::ModelNotFound).requiring_a_loaded_model();

        let _ = engine.load_model(&some_model());
        let result = engine.generate(&[], GenerationParams::default(), &mut |_: &str| {
            ControlFlow::Continue(())
        });

        assert_eq!(result, Err(InferenceError::NoModelLoaded));
    }

    #[test]
    fn it_reports_no_model_before_any_load() {
        assert_eq!(FakeEngine::default().loaded_model(), None);
    }

    #[test]
    fn it_reports_the_model_it_loaded() {
        let mut engine = FakeEngine::default();

        engine.load_model(&some_model()).unwrap();

        assert_eq!(engine.loaded_model(), Some(&some_model()));
    }

    #[test]
    fn it_reports_no_model_after_a_failed_load() {
        let mut engine = FakeEngine::failing_to_load(InferenceError::ModelNotFound);

        let _ = engine.load_model(&some_model());

        assert_eq!(engine.loaded_model(), None);
    }

    #[test]
    fn after_unloading_it_reports_no_model_and_refuses_to_reply_when_told_to() {
        let mut engine = FakeEngine::replying(&["Hi"]).requiring_a_loaded_model();
        engine.load_model(&some_model()).unwrap();

        engine.unload_model();
        let result = engine.generate(&[], GenerationParams::default(), &mut |_: &str| {
            ControlFlow::Continue(())
        });

        assert_eq!(engine.loaded_model(), None);
        assert_eq!(result, Err(InferenceError::NoModelLoaded));
    }

    #[test]
    fn it_records_each_load_and_generate_call() {
        let mut engine = FakeEngine::default();
        let messages = [Message::new(Role::User, "Hi").unwrap()];
        let params = GenerationParams {
            max_tokens: MaxTokens::new(16).unwrap(),
            ..Default::default()
        };

        engine.load_model(&some_model()).unwrap();
        engine
            .generate(&messages, params, &mut |_: &str| ControlFlow::Continue(()))
            .unwrap();

        assert_eq!(engine.load_calls(), [some_model()]);
        assert_eq!(
            engine.generate_calls(),
            [GenerateCall {
                messages: messages.to_vec(),
                params,
            }]
        );
    }
}
