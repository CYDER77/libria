use std::ops::ControlFlow;

use libria_domain::{GenerationParams, Message, ModelDescriptor};

use crate::ports::{InferenceEngine, InferenceError};

/// An inference engine that replies with scripted chunks, can be told to
/// fail, and records every call, so use cases can be tested without a model.
#[derive(Debug, Default)]
pub struct FakeEngine {
    chunks: Vec<String>,
    generate_failure: Option<InferenceError>,
    load_failure: Option<InferenceError>,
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

    /// The same engine, but each generation fails with `error` once all its
    /// chunks are handed over (at once when it has none).
    pub fn then_failing(self, error: InferenceError) -> Self {
        Self {
            generate_failure: Some(error),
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

    /// Every model it was asked to load, oldest first.
    pub fn load_calls(&self) -> &[ModelDescriptor] {
        &self.load_calls
    }

    /// Every generation it was asked for, oldest first.
    pub fn generate_calls(&self) -> &[GenerateCall] {
        &self.generate_calls
    }
}

impl InferenceEngine for FakeEngine {
    fn load_model(&mut self, model: &ModelDescriptor) -> Result<(), InferenceError> {
        self.load_calls.push(model.clone());
        match &self.load_failure {
            Some(error) => Err(error.clone()),
            None => Ok(()),
        }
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
        for chunk in &self.chunks {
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

#[cfg(test)]
mod tests {
    use libria_domain::{MaxTokens, ModelFormat, Role};

    use super::*;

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
