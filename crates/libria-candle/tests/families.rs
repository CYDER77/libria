//! One small real model of each family candle runs, beyond the Qwen2.5 of
//! the contract and the thinking model of `thinking_model.rs`: its network,
//! its chat template and its end tokens together.
//!
//! Ignored by default: LIBRIA_TEST_SAFETENSORS_FAMILIES names a folder that
//! holds one folder per model, named as its repository (README.md lists
//! them). Run them with `just test-families`. The families without a test
//! here have no small model that is open to all: their networks are compared
//! with transformers' in the unit tests alone.

// Clippy treats only `#[test]` functions as test code, not the helpers
// below; but this whole file is tests, where failing loudly is the point.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::path::PathBuf;

use libria_application::fakes::{FakeClock, FakeSystemMemory};
use libria_application::ports::{InferenceEngine, NextStep, StopReason};
use libria_candle::{CandleEngine, CandleSettings};
use libria_domain::{
    GenerationParams, MaxTokens, Message, ModelDescriptor, ModelFormat, Reply, ReplyPart, Role,
    Temperature,
};

/// The model of this `name`, loaded.
fn loaded(name: &str) -> CandleEngine {
    let folder: PathBuf = std::env::var_os("LIBRIA_TEST_SAFETENSORS_FAMILIES")
        .expect("LIBRIA_TEST_SAFETENSORS_FAMILIES must hold the path of the models' folder")
        .into();
    let mut engine = CandleEngine::new(
        CandleSettings::default(),
        Box::new(FakeSystemMemory::with_available(u64::MAX)),
        Box::new(FakeClock::default()),
    );
    let model = ModelDescriptor::new(name, folder.join(name), ModelFormat::Safetensors).unwrap();
    engine.load_model(&model).unwrap();
    engine
}

/// The whole answer to `messages`, which must end by itself.
fn answer(engine: &mut CandleEngine, messages: &[Message]) -> String {
    let mut params = GenerationParams {
        temperature: Some(Temperature::new(0.0).unwrap()),
        max_tokens: MaxTokens::new(60).unwrap(),
        ..GenerationParams::default()
    };
    params.thinking.enabled = false;
    let mut answer = String::new();
    let end = engine.generate(messages, params, &mut |part, chunk| {
        assert_eq!(part, ReplyPart::Answer, "told not to think");
        answer.push_str(chunk);
        NextStep::GoOn
    });
    assert_eq!(end, Ok(StopReason::Finished), "{answer:?}");
    answer
}

fn user(text: impl Into<String>) -> Message {
    Message::new(Role::User, text).unwrap()
}

/// Asks the model a question, then another that only makes sense after the
/// first.
fn converses(name: &str) {
    let mut engine = loaded(name);
    let mut messages = vec![user(
        "What is the capital of France? Answer in one short sentence.",
    )];
    let first = answer(&mut engine, &messages);
    assert!(first.contains("Paris"), "{first:?}");

    let reply = Reply {
        reasoning: String::new(),
        answer: first,
    };
    messages.push(Message::reply(reply, None).unwrap());
    messages.push(user("And of Italy? Answer in one short sentence."));
    let second = answer(&mut engine, &messages);
    assert!(second.contains("Rome"), "{second:?}");
}

/// Has the model find a word said some 3,000 tokens earlier: many blocks,
/// and places F16 cannot tell apart.
fn remembers(name: &str) {
    let mut engine = loaded(name);
    let rows: String = (1..=300)
        .map(|row| format!("Room {row} is painted {}.\n", ["grey", "white"][row % 2]))
        .collect();
    let question = format!(
        "The secret word is \"marmalade\".\n{rows}\nWhat is the secret word? Answer with that word only."
    );

    let found = answer(&mut engine, &[user(question)]);

    assert!(found.to_lowercase().contains("marmalade"), "{found:?}");
}

macro_rules! family {
    ($($test:ident: $rule:ident($name:literal);)*) => {$(
        #[test]
        #[ignore = "needs real models: set LIBRIA_TEST_SAFETENSORS_FAMILIES, then run `just test-families`"]
        fn $test() {
            $rule($name);
        }
    )*};
}

family! {
    llama_converses: converses("SmolLM2-135M-Instruct");
    llama_remembers: remembers("SmolLM2-135M-Instruct");
    qwen3_converses: converses("Qwen3-0.6B");
    qwen3_remembers: remembers("Qwen3-0.6B");
    qwen3_5_converses: converses("Qwen3.5-0.8B");
    qwen3_5_remembers: remembers("Qwen3.5-0.8B");
    phi3_converses: converses("Phi-4-mini-instruct");
    ministral_3_converses: converses("Ministral-3-3B-Instruct-2512-BF16");
    smollm3_converses: converses("SmolLM3-3B");
}
