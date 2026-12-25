//! The `InferenceEngine` contract, run against candle: the very rules the
//! fake engine, the engine registry and llama.cpp follow.
//!
//! The rules that need a chat model are ignored by default because they
//! need a safetensors model folder: set LIBRIA_TEST_SAFETENSORS_MODEL to
//! its path and run `just test-safetensors` (README.md suggests a small
//! model).

// Clippy treats only `#[test]` functions as test code, not the helpers
// below; but this whole file is tests, where failing loudly is the point.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod support;

use std::fs;
use std::num::NonZeroU32;
use std::path::PathBuf;

use libria_application::contract::inference_engine::{CONTEXT_WINDOW_TOKENS, EngineBench};
use libria_application::fakes::{FakeClock, FakeSystemMemory};
use libria_application::ports::{InferenceEngine, InferenceError, NextStep};
use libria_candle::{CandleEngine, CandleSettings};
use libria_domain::{
    GenerationParams, MaxTokens, MemoryShortage, Message, ModelDescriptor, ModelFormat, Reason,
    Role, Temperature,
};
use support::{Writes, safetensors_model, write_tiny_model};
use tempfile::TempDir;

/// Engines with a small context window on a computer with plenty of
/// memory, and model folders in a temporary folder of their own, removed
/// when the bench is dropped.
struct CandleBench {
    folder: TempDir,
}

impl CandleBench {
    fn new() -> Self {
        Self {
            folder: TempDir::new().unwrap(),
        }
    }
}

/// The folder of the real chat model the ignored rules load.
fn chat_model_folder() -> PathBuf {
    std::env::var_os("LIBRIA_TEST_SAFETENSORS_MODEL")
        .expect(
            "LIBRIA_TEST_SAFETENSORS_MODEL must hold the path of a safetensors chat model's folder",
        )
        .into()
}

impl EngineBench for CandleBench {
    type Engine = CandleEngine;

    fn engine(&mut self) -> CandleEngine {
        let settings = CandleSettings {
            context_size: NonZeroU32::new(CONTEXT_WINDOW_TOKENS),
        };
        CandleEngine::new(
            settings,
            Box::new(FakeSystemMemory::with_available(u64::MAX)),
            Box::new(FakeClock::default()),
        )
    }

    fn chat_model(&mut self) -> ModelDescriptor {
        safetensors_model(chat_model_folder())
    }

    fn missing_model(&mut self) -> ModelDescriptor {
        safetensors_model(self.folder.path().join("missing"))
    }

    fn damaged_model(&mut self) -> ModelDescriptor {
        // Every file is there, but the weights are not safetensors.
        let model = write_tiny_model(&self.folder.path().join("damaged"), Writes::Nothing);
        fs::write(
            model.path().join("model.safetensors"),
            b"not safetensors at all",
        )
        .unwrap();
        model
    }

    fn foreign_model(&mut self) -> ModelDescriptor {
        let path = self.folder.path().join("model.gguf");
        fs::write(&path, b"GGUF\x03\x00\x00\x00").unwrap();
        ModelDescriptor::new("GGUF file", path, ModelFormat::Gguf).unwrap()
    }
}

libria_application::inference_engine_contract!(
    CandleBench::new,
    chat_model_rules: [
        #[ignore = "needs a real model: set LIBRIA_TEST_SAFETENSORS_MODEL, then run `just test-safetensors`"]
    ],
);

/// The memory a real model needs is estimated from its weights in F16,
/// before any is read: Qwen2.5-0.5B-Instruct, the suggested model, holds
/// 494 million weights (988 MB in BF16), so it needs about 1.8 GB with the
/// shortest window, 16,384 tokens, and less than 3 GB.
#[test]
#[ignore = "needs a real model: set LIBRIA_TEST_SAFETENSORS_MODEL, then run `just test-safetensors`"]
fn the_memory_a_real_model_needs_is_about_its_weights_in_f16() {
    let model = safetensors_model(chat_model_folder());
    let mut engine = CandleEngine::new(
        CandleSettings::default(),
        Box::new(FakeSystemMemory::with_available(1)),
        Box::new(FakeClock::default()),
    );
    let weights_file = fs::metadata(model.path().join("model.safetensors"));
    let weights_in_f16 = weights_file.map(|file| file.len()).unwrap_or(0);

    let refused = engine.load_model(&model);

    let Err(InferenceError::Unusable {
        reason: Reason::TooLarge(Some(MemoryShortage { needed_bytes, .. })),
        ..
    }) = refused
    else {
        panic!("expected a refusal for lack of memory, got {refused:?}");
    };
    assert!(
        (weights_in_f16..3_000_000_000).contains(&needed_bytes),
        "needs {needed_bytes} bytes for {weights_in_f16} bytes of weights"
    );
}

/// Reading a conversation in blocks, each token in its own place: past
/// 2,048 tokens, candle's own network loses that place in F16.
#[test]
#[ignore = "needs a real model: set LIBRIA_TEST_SAFETENSORS_MODEL, then run `just test-safetensors`"]
fn a_real_model_finds_a_word_said_thousands_of_tokens_earlier() {
    let mut engine = CandleEngine::new(
        CandleSettings::default(),
        Box::new(FakeSystemMemory::with_available(u64::MAX)),
        Box::new(FakeClock::default()),
    );
    engine
        .load_model(&safetensors_model(chat_model_folder()))
        .unwrap();
    let rows: String = (1..=350)
        .map(|row| format!("Room {row} is painted {}.\n", ["grey", "white"][row % 2]))
        .collect();
    let question = format!(
        "The secret word is \"marmalade\".\n{rows}\nWhat is the secret word? Answer with that word only."
    );
    let messages = [Message::new(Role::User, question).unwrap()];
    let params = GenerationParams {
        temperature: Some(Temperature::new(0.0).unwrap()),
        max_tokens: MaxTokens::new(12).unwrap(),
        ..GenerationParams::default()
    };
    let tokens = engine.count_tokens(&messages, params).unwrap();
    assert!((3_000..6_000).contains(&tokens), "{tokens} tokens");

    let mut reply = String::new();
    engine
        .generate(&messages, params, &mut |_, chunk| {
            reply.push_str(chunk);
            NextStep::GoOn
        })
        .unwrap();

    assert!(reply.to_lowercase().contains("marmalade"), "{reply:?}");
}
