//! Tests against a real GGUF chat model. They are ignored by default
//! because they need a model file: set LIBRIA_TEST_MODEL to its path and
//! run `just test-model` (README.md suggests a small model).

// Clippy treats only `#[test]` functions as test code, not the helpers
// below; but this whole file is tests, where failing loudly is the point.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::num::NonZeroU32;
use std::ops::ControlFlow;
use std::path::PathBuf;

use libria_application::ports::{InferenceEngine, InferenceError};
use libria_domain::{
    GenerationParams, MaxTokens, Message, ModelDescriptor, ModelFormat, Role, Seed, Temperature,
};
use libria_llama::{LlamaEngine, LlamaSettings};

fn model_from_env() -> ModelDescriptor {
    let path = std::env::var_os("LIBRIA_TEST_MODEL")
        .map(PathBuf::from)
        .expect("LIBRIA_TEST_MODEL must hold the path of a GGUF chat model");
    ModelDescriptor::new("Test model", path, ModelFormat::Gguf).unwrap()
}

/// An engine with the test model loaded and a small context window, so the
/// tests stay light.
fn loaded_engine(context_size: u32) -> LlamaEngine {
    let mut engine = LlamaEngine::new(LlamaSettings {
        context_size: NonZeroU32::new(context_size).unwrap(),
        ..LlamaSettings::default()
    });
    engine.load_model(&model_from_env()).unwrap();
    engine
}

/// Reproducible settings: temperature 0 always picks the likeliest token.
fn deterministic(max_tokens: u32) -> GenerationParams {
    GenerationParams {
        temperature: Temperature::new(0.0).unwrap(),
        max_tokens: MaxTokens::new(max_tokens).unwrap(),
        seed: Seed::fixed(42).unwrap(),
        ..GenerationParams::default()
    }
}

fn user(text: &str) -> Message {
    Message::new(Role::User, text).unwrap()
}

/// Runs a generation and returns its outcome and every chunk received.
/// `keep_going` sees the chunks received so far and says whether to go on.
fn generate(
    engine: &mut LlamaEngine,
    messages: &[Message],
    params: GenerationParams,
    keep_going: impl Fn(&[String]) -> bool,
) -> (Result<(), InferenceError>, Vec<String>) {
    let mut chunks = Vec::new();
    let outcome = engine.generate(messages, params, &mut |chunk: &str| {
        chunks.push(chunk.to_owned());
        if keep_going(&chunks) {
            ControlFlow::Continue(())
        } else {
            ControlFlow::Break(())
        }
    });
    (outcome, chunks)
}

#[test]
#[ignore = "needs a real model: set LIBRIA_TEST_MODEL, then run `just test-model`"]
fn a_short_reply_is_streamed_in_valid_chunks_and_ends_on_its_own() {
    let mut engine = loaded_engine(1024);
    let max_tokens = 200;
    let messages = [
        Message::new(Role::System, "Tu réponds en français.").unwrap(),
        user(
            "En une phrase complète : quelle est la capitale de la France, et pourquoi est-elle célèbre ?",
        ),
    ];

    let (outcome, chunks) = generate(&mut engine, &messages, deterministic(max_tokens), |_| true);

    assert_eq!(outcome, Ok(()));
    let reply = chunks.concat();
    assert!(
        chunks.len() > 1,
        "expected a streamed reply, got {chunks:?}"
    );
    assert!(reply.contains("Paris"), "unexpected reply: {reply:?}");
    // A French reply has accents, which are several bytes long in UTF-8.
    assert!(!reply.is_ascii(), "expected accented characters: {reply:?}");
    // Every chunk is a &str, so valid UTF-8 by type; a character cut between
    // two tokens would still show up here as a replacement character.
    assert!(!reply.contains('\u{FFFD}'), "damaged text: {reply:?}");
    // Each token gives at most one chunk, so fewer chunks than max_tokens
    // means the model stopped by itself, on its end-of-generation token.
    assert!(
        chunks.len() < max_tokens as usize,
        "never stopped: {reply:?}"
    );
}

#[test]
#[ignore = "needs a real model: set LIBRIA_TEST_MODEL, then run `just test-model`"]
fn a_reply_stops_as_soon_as_the_caller_cancels() {
    let mut engine = loaded_engine(1024);
    let messages = [user("Write a long story about a lighthouse keeper.")];

    let (outcome, chunks) = generate(&mut engine, &messages, deterministic(200), |chunks| {
        chunks.len() < 3
    });

    assert_eq!(outcome, Ok(()));
    assert_eq!(chunks.len(), 3, "chunks received: {chunks:?}");
}

#[test]
#[ignore = "needs a real model: set LIBRIA_TEST_MODEL, then run `just test-model`"]
fn a_reply_stops_at_max_tokens() {
    let mut engine = loaded_engine(1024);
    let messages = [user("Write a long story about a lighthouse keeper.")];

    let (outcome, chunks) = generate(&mut engine, &messages, deterministic(5), |_| true);

    assert_eq!(outcome, Ok(()));
    assert!(
        (1..=5).contains(&chunks.len()),
        "chunks received: {chunks:?}"
    );
}

#[test]
#[ignore = "needs a real model: set LIBRIA_TEST_MODEL, then run `just test-model`"]
fn a_prompt_longer_than_the_context_window_is_refused() {
    let mut engine = loaded_engine(64);
    let messages = [user(&"This sentence is far too long. ".repeat(40))];

    let (outcome, chunks) = generate(&mut engine, &messages, deterministic(16), |_| true);

    assert_eq!(outcome, Err(InferenceError::ContextTooLong));
    assert!(chunks.is_empty());
}

#[test]
#[ignore = "needs a real model: set LIBRIA_TEST_MODEL, then run `just test-model`"]
fn the_loaded_model_is_reported_and_kept_when_a_missing_file_is_refused() {
    let mut engine = loaded_engine(512);
    let missing =
        ModelDescriptor::new("Missing", "/no/such/model.gguf", ModelFormat::Gguf).unwrap();

    let loaded = engine.loaded_model().cloned();
    let refused = engine.load_model(&missing);

    assert_eq!(loaded, Some(model_from_env()));
    assert_eq!(refused, Err(InferenceError::ModelNotFound));
    assert_eq!(engine.loaded_model(), Some(&model_from_env()));
}
