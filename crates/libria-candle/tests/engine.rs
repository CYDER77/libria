//! What the candle engine does beyond the `InferenceEngine` contract, on
//! tiny models the tests write: no model file is needed.

// This whole file is tests, where failing loudly is the point.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod support;

use std::fs;
use std::num::NonZeroU32;
use std::ops::ControlFlow;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use libria_application::fakes::FakeSystemMemory;
use libria_application::ports::{InferenceEngine, InferenceError, SystemMemory};
use libria_candle::{CandleEngine, CandleSettings};
use libria_domain::{
    GenerationParams, MaxTokens, MemoryShortage, Message, ModelDescriptor, Reason, Role, Seed,
    Temperature,
};
use support::{TRAINED_CONTEXT, Writes, write_tiny_model};
use tempfile::TempDir;

/// An engine on a computer with plenty of memory to spare.
fn engine() -> CandleEngine {
    engine_with_memory(FakeSystemMemory::with_available(u64::MAX))
}

fn engine_with_memory(memory: impl SystemMemory + Send + 'static) -> CandleEngine {
    CandleEngine::new(CandleSettings::default(), Box::new(memory))
}

fn deterministic(max_tokens: u32) -> GenerationParams {
    GenerationParams {
        temperature: Some(Temperature::new(0.0).unwrap()),
        max_tokens: MaxTokens::new(max_tokens).unwrap(),
        seed: Seed::fixed(42).unwrap(),
        ..GenerationParams::default()
    }
}

fn hello() -> [Message; 1] {
    [Message::new(Role::User, "Hello").unwrap()]
}

/// Runs a generation and returns its outcome and every chunk received,
/// asking to stop once `stop_after` chunks have come.
fn generate(
    engine: &mut CandleEngine,
    messages: &[Message],
    params: GenerationParams,
    stop_after: usize,
) -> (Result<(), InferenceError>, Vec<String>) {
    let mut chunks = Vec::new();
    let outcome = engine.generate(messages, params, &mut |chunk: &str| {
        chunks.push(chunk.to_owned());
        if chunks.len() < stop_after {
            ControlFlow::Continue(())
        } else {
            ControlFlow::Break(())
        }
    });
    (outcome, chunks)
}

/// A tiny model that always writes `writes`, in a folder of its own.
fn tiny_model(writes: Writes) -> (TempDir, ModelDescriptor) {
    let folder = TempDir::new().unwrap();
    let model = write_tiny_model(&folder.path().join("model"), writes);
    (folder, model)
}

#[test]
fn a_model_writes_one_chunk_per_token_until_max_tokens() {
    let (_folder, model) = tiny_model(Writes::Letter('a'));
    let mut engine = engine();
    engine.load_model(&model).unwrap();

    let (outcome, chunks) = generate(&mut engine, &hello(), deterministic(5), usize::MAX);

    assert_eq!(outcome, Ok(()));
    assert_eq!(chunks, ["a", "a", "a", "a", "a"]);
}

#[test]
fn a_reply_ends_when_the_model_writes_an_end_token() {
    let (_folder, model) = tiny_model(Writes::Nothing);
    let mut engine = engine();
    engine.load_model(&model).unwrap();

    let (outcome, chunks) = generate(&mut engine, &hello(), deterministic(5), usize::MAX);

    assert_eq!(outcome, Ok(()));
    assert_eq!(chunks, Vec::<String>::new());
}

#[test]
fn a_reply_stops_as_soon_as_the_caller_says_break() {
    let (_folder, model) = tiny_model(Writes::Letter('a'));
    let mut engine = engine();
    engine.load_model(&model).unwrap();

    let (outcome, chunks) = generate(&mut engine, &hello(), deterministic(50), 3);

    assert_eq!(outcome, Ok(()));
    assert_eq!(chunks.len(), 3);
}

#[test]
fn a_model_writes_the_same_reply_twice_in_a_row() {
    // Each reply starts from a fresh state: nothing of the last one is kept.
    let (_folder, model) = tiny_model(Writes::Letter('b'));
    let mut engine = engine();
    engine.load_model(&model).unwrap();

    let first = generate(&mut engine, &hello(), deterministic(3), usize::MAX);
    let second = generate(&mut engine, &hello(), deterministic(3), usize::MAX);

    assert_eq!(first, (Ok(()), vec!["b".to_owned(); 3]));
    assert_eq!(second, first);
}

#[test]
fn the_context_window_is_capped_at_the_length_the_model_was_trained_on() {
    let (_folder, model) = tiny_model(Writes::Letter('a'));
    let mut engine = engine();
    engine.load_model(&model).unwrap();
    // One token per byte: with the template's markers, more than the 64
    // tokens the model was trained on, though far less than the 4096 of
    // the engine's settings.
    let long = [Message::new(Role::User, "x".repeat(TRAINED_CONTEXT)).unwrap()];

    let (outcome, chunks) = generate(&mut engine, &long, deterministic(5), usize::MAX);

    assert_eq!(outcome, Err(InferenceError::ContextTooLong));
    assert_eq!(chunks, Vec::<String>::new());
}

#[test]
fn a_reply_stops_when_the_context_window_is_full() {
    let (_folder, model) = tiny_model(Writes::Letter('a'));
    let mut engine = engine();
    engine.load_model(&model).unwrap();
    // "<|im_start|>user\n" + 20 bytes + "<|im_end|>\n<|im_start|>assistant\n":
    // 1 + 5 + 20 + 1 + 1 + 1 + 10 = 39 tokens, leaving 25 of the 64.
    let messages = [Message::new(Role::User, "y".repeat(20)).unwrap()];

    let (outcome, chunks) = generate(&mut engine, &messages, deterministic(200), usize::MAX);

    assert_eq!(outcome, Ok(()));
    assert_eq!(chunks.len(), TRAINED_CONTEXT - 39);
}

#[test]
fn a_smaller_context_window_than_the_model_s_is_kept() {
    let (_folder, model) = tiny_model(Writes::Letter('a'));
    let settings = CandleSettings {
        context_size: NonZeroU32::new(40).unwrap(),
    };
    let mut engine = CandleEngine::new(settings, Box::new(FakeSystemMemory::unknown()));
    engine.load_model(&model).unwrap();
    let messages = [Message::new(Role::User, "y".repeat(20)).unwrap()];

    let (_, chunks) = generate(&mut engine, &messages, deterministic(200), usize::MAX);

    assert_eq!(chunks.len(), 40 - 39);
}

#[test]
fn each_file_a_model_folder_lacks_is_named() {
    for lacking in [
        "config.json",
        "tokenizer.json",
        "tokenizer_config.json",
        "model.safetensors",
    ] {
        let (_folder, model) = tiny_model(Writes::Letter('a'));
        fs::remove_file(model.path().join(lacking)).unwrap();

        assert_eq!(
            engine().load_model(&model),
            Err(Reason::MissingFiles(Some(lacking.to_owned())).into())
        );
    }
}

#[test]
fn a_model_of_another_architecture_is_refused_by_its_name() {
    let (_folder, model) = tiny_model(Writes::Letter('a'));
    let config = support::CONFIG.replace(r#""model_type": "qwen2""#, r#""model_type": "mamba""#);
    fs::write(model.path().join("config.json"), config).unwrap();

    assert_eq!(
        engine().load_model(&model),
        Err(Reason::UnknownArchitecture("mamba".to_owned()).into())
    );
}

#[test]
fn a_model_without_a_chat_template_is_refused() {
    let (_folder, model) = tiny_model(Writes::Letter('a'));
    fs::write(
        model.path().join("tokenizer_config.json"),
        r#"{"eos_token": "<|im_end|>"}"#,
    )
    .unwrap();

    assert_eq!(
        engine().load_model(&model),
        Err(Reason::NoChatTemplate.into())
    );
}

#[test]
fn weights_that_lack_a_layer_the_architecture_needs_are_an_incomplete_model() {
    let (_folder, model) = tiny_model(Writes::Letter('a'));
    let config = support::CONFIG.replace(r#""num_hidden_layers": 2"#, r#""num_hidden_layers": 3"#);
    fs::write(model.path().join("config.json"), config).unwrap();

    assert_eq!(
        engine().load_model(&model),
        Err(Reason::MissingFiles(None).into())
    );
}

#[test]
fn weights_cut_short_are_refused_as_damaged_without_naming_the_user_s_folder() {
    let (folder, model) = tiny_model(Writes::Letter('a'));
    let weights = model.path().join("model.safetensors");
    let length = fs::metadata(&weights).unwrap().len();
    let file = fs::File::options().write(true).open(&weights).unwrap();
    file.set_len(length - 1).unwrap();

    let refused = engine().load_model(&model);

    let Err(InferenceError::Unusable { reason, details }) = refused else {
        panic!("{refused:?}");
    };
    assert_eq!(reason, Reason::DamagedFile);
    let details = details.unwrap();
    assert!(details.contains("model.safetensors"), "{details}");
    let folder = folder.path().to_string_lossy().into_owned();
    assert!(!details.contains(&folder), "{details}");
}

#[test]
fn a_refused_model_folder_keeps_the_model_loaded() {
    let (_folder, loaded) = tiny_model(Writes::Letter('a'));
    let (_other, lacking) = tiny_model(Writes::Letter('b'));
    fs::remove_file(lacking.path().join("tokenizer.json")).unwrap();
    let mut engine = engine();
    engine.load_model(&loaded).unwrap();

    assert!(engine.load_model(&lacking).is_err());

    assert_eq!(engine.loaded_model(), Some(&loaded));
}

#[test]
fn a_model_that_needs_more_memory_than_the_computer_has_to_spare_is_refused() {
    let (_folder, model) = tiny_model(Writes::Letter('a'));
    let mut engine = engine_with_memory(FakeSystemMemory::with_available(1_000));

    let refused = engine.load_model(&model);

    assert!(
        matches!(
            refused,
            Err(InferenceError::Unusable {
                reason: Reason::TooLarge(Some(MemoryShortage {
                    needed_bytes,
                    available_bytes: 1_000,
                })),
                details: None,
            }) if needed_bytes > 1_000
        ),
        "{refused:?}"
    );
    assert_eq!(engine.loaded_model(), None);
}

#[test]
fn the_memory_to_spare_is_measured_once_the_model_loaded_is_freed() {
    // The memory the loaded model takes is given back before the new one
    // is measured: a model that fits only then is loaded, and one that does
    // not fit even then leaves no model loaded.
    let available = Arc::new(AtomicU64::new(u64::MAX));
    let (_folder, model) = tiny_model(Writes::Letter('a'));
    let mut engine = engine_with_memory(SharedMemory(Arc::clone(&available)));
    engine.load_model(&model).unwrap();
    available.store(1_000, Ordering::SeqCst);

    let refused = engine.load_model(&model);

    assert!(matches!(
        refused,
        Err(InferenceError::Unusable {
            reason: Reason::TooLarge(_),
            ..
        })
    ));
    assert_eq!(engine.loaded_model(), None);
}

#[test]
fn a_model_clearly_too_large_is_refused_before_the_one_loaded_is_freed() {
    let available = Arc::new(AtomicU64::new(u64::MAX));
    let (_folder, model) = tiny_model(Writes::Letter('a'));
    let mut engine = engine_with_memory(SharedMemory(Arc::clone(&available)));
    assert_eq!(engine.held_bytes(), 0);
    available.store(0, Ordering::SeqCst);

    let alone = engine.check_model(&model, 0);
    let beside_another = engine.check_model(&model, 1 << 30);

    assert!(
        matches!(
            alone,
            Err(InferenceError::Unusable {
                reason: Reason::TooLarge(_),
                ..
            })
        ),
        "{alone:?}"
    );
    // What another engine is about to free counts, and so does its own.
    assert_eq!(beside_another, Ok(()));
    available.store(u64::MAX, Ordering::SeqCst);
    engine.load_model(&model).unwrap();
    available.store(0, Ordering::SeqCst);
    assert_eq!(engine.check_model(&model, 0), Ok(()));
}

#[test]
fn a_model_loads_when_the_system_does_not_say_how_much_memory_it_has_to_spare() {
    let (_folder, model) = tiny_model(Writes::Letter('a'));
    let mut engine = engine_with_memory(FakeSystemMemory::unknown());

    assert_eq!(engine.load_model(&model), Ok(()));
}

/// A computer whose memory to spare the test changes as it goes.
struct SharedMemory(Arc<AtomicU64>);

impl SystemMemory for SharedMemory {
    fn total_bytes(&self) -> Option<u64> {
        self.available_bytes()
    }

    fn available_bytes(&self) -> Option<u64> {
        Some(self.0.load(Ordering::SeqCst))
    }
}
