use std::cell::Cell;
use std::path::{Path, PathBuf};

use libria_domain::{
    GenerationParams, Message, ModelDescriptor, ModelFormat, ModelSettings, ReplyPart, Role,
    SamplingValue,
};

use crate::ports::{
    InferenceEngine, InferenceError, NextStep, OnChunk, StopReason, ThinkingControls,
};

/// An inference engine that replies with scripted chunks, can be told to
/// fail, and records every call, so use cases can be tested without a model.
///
/// By default it loads any model and replies at any length; each `with`
/// or `-ing` method makes it stricter, as a real engine is.
#[derive(Debug, Default)]
pub struct FakeEngine {
    reasoning: Vec<String>,
    thinking_controls: ThinkingControls,
    chunks: Vec<String>,
    echo: bool,
    counts: bool,
    generate_failure: Option<InferenceError>,
    load_failure: Option<InferenceError>,
    refused_paths: Vec<(PathBuf, InferenceError)>,
    format: Option<ModelFormat>,
    context_window: Option<usize>,
    sampling: Vec<SamplingValue>,
    counting_failure: Option<InferenceError>,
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

    /// The same engine, whose model thinks before each reply, in these
    /// chunks, unless it is told not to and `controls` lets it be.
    pub fn thinking(self, reasoning: &[&str], controls: ThinkingControls) -> Self {
        Self {
            reasoning: reasoning.iter().map(|chunk| chunk.to_string()).collect(),
            thinking_controls: controls,
            ..self
        }
    }

    /// The same engine, but asked to count, or to go on counting, it does so
    /// for ever, one number per chunk; asked for a long story, it writes one
    /// that has no end.
    pub fn counting_when_asked(self) -> Self {
        Self {
            counts: true,
            ..self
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
    /// [`InferenceError::ContextTooLong`], and a reply ends once the two,
    /// each chunk counting as a word, fill it.
    pub fn with_context_window(self, words: usize) -> Self {
        Self {
            context_window: Some(words),
            ..self
        }
    }

    /// The same engine, whose models run with these sampling settings when the
    /// user chose none.
    pub fn sampling_with(self, sampling: Vec<SamplingValue>) -> Self {
        Self { sampling, ..self }
    }

    /// The same engine, but it fails to count tokens, with `error`.
    pub fn failing_to_count(self, error: InferenceError) -> Self {
        Self {
            counting_failure: Some(error),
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

    /// Whether it misses the model it needs to reply.
    fn lacks_a_model(&self) -> bool {
        self.requires_loaded_model && self.loaded_model.is_none()
    }

    /// The words of `messages`, each of which counts as a token.
    fn words_of(messages: &[Message]) -> usize {
        messages
            .iter()
            .map(|message| message.text().split_whitespace().count())
            .sum()
    }

    /// How many chunks fit in the context window after `messages`; `None`
    /// when they do not fit themselves.
    fn room_after(&self, messages: &[Message]) -> Option<usize> {
        let words = Self::words_of(messages);
        self.context_window
            .map_or(Some(usize::MAX), |window| window.checked_sub(words))
    }

    /// The chunks of the answer that follows `messages`.
    fn answer_to(&self, messages: &[Message]) -> Box<dyn Iterator<Item = String>> {
        let last = messages.last();
        let text = last.map(Message::text).unwrap_or_default();
        if self.echo {
            let words: Vec<String> = text.split_inclusive(' ').map(str::to_owned).collect();
            return Box::new(words.into_iter());
        }
        let goes_on = last.is_some_and(|last| last.role() == Role::Assistant);
        if self.counts && (goes_on || text.starts_with("Count")) {
            let numbers = text.split(|character: char| !character.is_ascii_digit());
            let mut counted = numbers.filter_map(|number| number.parse::<u32>().ok());
            let first = if goes_on {
                counted.next_back().map_or(1, |number| number + 1)
            } else {
                1
            };
            return Box::new((first..).map(|number| format!(" {number},")));
        }
        if self.counts && text.contains("long story") {
            return Box::new(std::iter::repeat_with(|| "and then ".to_owned()));
        }
        Box::new(self.chunks.clone().into_iter())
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

    fn thinking_controls(&self) -> ThinkingControls {
        self.thinking_controls.clone()
    }

    /// Those of its context window; none without one.
    fn settings(&self) -> Option<ModelSettings> {
        let window = self.context_window.filter(|_| !self.lacks_a_model())?;
        Some(ModelSettings {
            context_tokens: u32::try_from(window).unwrap_or(u32::MAX),
            trained_tokens: None,
            reasons: !self.reasoning.is_empty(),
            sampling: self.sampling.clone(),
        })
    }

    fn count_tokens(
        &mut self,
        messages: &[Message],
        _params: GenerationParams,
    ) -> Result<u32, InferenceError> {
        if self.lacks_a_model() {
            return Err(InferenceError::NoModelLoaded);
        }
        match &self.counting_failure {
            Some(error) => Err(error.clone()),
            None => Ok(u32::try_from(Self::words_of(messages)).unwrap_or(u32::MAX)),
        }
    }

    fn generate(
        &mut self,
        messages: &[Message],
        params: GenerationParams,
        on_chunk: &mut OnChunk<'_>,
    ) -> Result<StopReason, InferenceError> {
        self.generate_calls.push(GenerateCall {
            messages: messages.to_vec(),
            params,
        });
        if self.lacks_a_model() {
            return Err(InferenceError::NoModelLoaded);
        }
        let room = self
            .room_after(messages)
            .ok_or(InferenceError::ContextTooLong)?;
        // A real engine writes at most one chunk per token.
        let max_tokens = usize::try_from(params.max_tokens.value()).unwrap_or(usize::MAX);
        let (most_chunks, limit) = if room < max_tokens {
            let window = self.context_window.unwrap_or_default();
            let window = u32::try_from(window).unwrap_or(u32::MAX);
            (room, StopReason::FullContext(window))
        } else {
            (max_tokens, StopReason::MaxTokens)
        };

        // A reply that goes on in its answer is done with its reasoning.
        let answering = messages
            .last()
            .is_some_and(|last| last.role() == Role::Assistant && !last.text().is_empty());
        let told_not_to = !params.thinking.enabled && self.thinking_controls.can_be_turned_off;
        let thinks = !answering && !told_not_to;
        let reasoning = self.reasoning.iter().filter(|_| thinks).cloned();
        let reasoning = reasoning.map(|chunk| (ReplyPart::Reasoning, chunk));
        let answer = self
            .answer_to(messages)
            .map(|chunk| (ReplyPart::Answer, chunk));
        let mut chunks = reasoning.chain(answer);
        let (mut written, mut reasoning_ended) = (0, false);
        for (part, chunk) in chunks.by_ref() {
            if part == ReplyPart::Reasoning && reasoning_ended {
                continue;
            }
            if written == most_chunks {
                return Ok(limit);
            }
            written += 1;
            match on_chunk(part, &chunk) {
                NextStep::GoOn => {}
                NextStep::EndReasoning => reasoning_ended = self.thinking_controls.can_be_ended,
                NextStep::Stop => return Ok(StopReason::Cancelled),
            }
        }
        match &self.generate_failure {
            Some(error) => Err(error.clone()),
            None => Ok(StopReason::Finished),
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
        .counting_when_asked()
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
    use crate::contract::thinking_model;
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
    fn a_thinking_engine_follows_the_contract_of_the_models_that_think() {
        let controls = ThinkingControls {
            can_be_turned_off: true,
            can_be_ended: true,
            efforts: Vec::new(),
        };
        let mut engine = FakeEngine::replying(&["42", "."]).thinking(&["Hmm. "; 50], controls);

        thinking_model::every_rule(&mut engine);
    }

    #[test]
    fn it_hands_over_its_scripted_chunks_in_order() {
        let mut engine = FakeEngine::replying(&["Hel", "lo", "!"]);
        let mut received = Vec::new();

        let result = engine.generate(&[], GenerationParams::default(), &mut |_, chunk| {
            received.push(chunk.to_owned());
            NextStep::GoOn
        });

        assert_eq!(result, Ok(StopReason::Finished));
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

        let result = engine.generate(&messages, GenerationParams::default(), &mut |_, chunk| {
            received.push(chunk.to_owned());
            NextStep::GoOn
        });

        assert_eq!(result, Ok(StopReason::Finished));
        assert_eq!(received, ["Hello ", "there, ", "model"]);
    }

    #[test]
    fn it_stops_as_soon_as_it_is_told_to() {
        let mut engine = FakeEngine::replying(&["Once", " upon", " a time"]);
        let mut received = Vec::new();

        let result = engine.generate(&[], GenerationParams::default(), &mut |_, chunk| {
            received.push(chunk.to_owned());
            if received.len() == 2 {
                NextStep::Stop
            } else {
                NextStep::GoOn
            }
        });

        assert_eq!(result, Ok(StopReason::Cancelled));
        assert_eq!(received, ["Once", " upon"]);
    }

    #[test]
    fn it_fails_after_its_chunks_when_told_to() {
        let mut engine =
            FakeEngine::replying(&["Hel"]).then_failing(InferenceError::ContextTooLong);
        let mut received = Vec::new();

        let result = engine.generate(&[], GenerationParams::default(), &mut |_, chunk| {
            received.push(chunk.to_owned());
            NextStep::GoOn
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
        let mut collect = |_: ReplyPart, chunk: &str| {
            received.push(chunk.to_owned());
            NextStep::GoOn
        };

        let before_loading = engine.generate(&[], GenerationParams::default(), &mut collect);
        engine.load_model(&some_model()).unwrap();
        let after_loading = engine.generate(&[], GenerationParams::default(), &mut collect);

        assert_eq!(before_loading, Err(InferenceError::NoModelLoaded));
        assert_eq!(after_loading, Ok(StopReason::Finished));
        assert_eq!(received, ["Hi"]);
    }

    #[test]
    fn when_told_to_it_still_refuses_to_reply_after_a_failed_load() {
        let mut engine =
            FakeEngine::failing_to_load(InferenceError::ModelNotFound).requiring_a_loaded_model();

        let _ = engine.load_model(&some_model());
        let result = engine.generate(&[], GenerationParams::default(), &mut |_, _| NextStep::GoOn);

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
        let result = engine.generate(&[], GenerationParams::default(), &mut |_, _| NextStep::GoOn);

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
            .generate(&messages, params, &mut |_, _| NextStep::GoOn)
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
