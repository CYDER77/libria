//! What the candle engine does beyond the `InferenceEngine` contract, on
//! tiny models the tests write: no model file is needed.

// This whole file is tests, where failing loudly is the point.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod support;

use std::fs;
use std::num::NonZeroU32;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use libria_application::fakes::{FakeClock, FakeSystemMemory};
use libria_application::ports::{
    InferenceEngine, InferenceError, NextStep, StopReason, SystemMemory, ThinkingControls,
};
use libria_candle::{CandleEngine, CandleSettings};
use libria_domain::{
    GenerationParams, Interruption, MaxTokens, MemoryShortage, Message, ModelDescriptor,
    ModelSettings, Reason, Reply, ReplyPart, Role, SamplingSetting, Seed, SettingSource,
    Temperature, ThinkingChoice,
};
use support::{
    OutgrowsF16, TRAINED_CONTEXT, Writes, write_tiny_model, write_tiny_model_outgrowing_f16,
    write_tiny_model_with_template,
};
use tempfile::TempDir;

/// An engine on a computer with plenty of memory to spare.
fn engine() -> CandleEngine {
    engine_with_memory(FakeSystemMemory::with_available(u64::MAX))
}

fn engine_with_memory(memory: impl SystemMemory + Send + 'static) -> CandleEngine {
    CandleEngine::new(
        CandleSettings::default(),
        Box::new(memory),
        Box::new(FakeClock::default()),
    )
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
) -> (Result<StopReason, InferenceError>, Vec<String>) {
    let mut chunks = Vec::new();
    let outcome = engine.generate(messages, params, &mut |part, chunk| {
        assert_eq!(part, ReplyPart::Answer, "this model does not think");
        chunks.push(chunk.to_owned());
        if chunks.len() < stop_after {
            NextStep::GoOn
        } else {
            NextStep::Stop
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

    assert_eq!(outcome, Ok(StopReason::MaxTokens));
    assert_eq!(chunks, ["a", "a", "a", "a", "a"]);
}

#[test]
fn a_reply_ends_when_the_model_writes_an_end_token() {
    let (_folder, model) = tiny_model(Writes::Nothing);
    let mut engine = engine();
    engine.load_model(&model).unwrap();

    let (outcome, chunks) = generate(&mut engine, &hello(), deterministic(5), usize::MAX);

    assert_eq!(outcome, Ok(StopReason::Finished));
    assert_eq!(chunks, Vec::<String>::new());
}

#[test]
fn a_reply_stops_as_soon_as_the_caller_says_so() {
    let (_folder, model) = tiny_model(Writes::Letter('a'));
    let mut engine = engine();
    engine.load_model(&model).unwrap();

    let (outcome, chunks) = generate(&mut engine, &hello(), deterministic(50), 3);

    assert_eq!(outcome, Ok(StopReason::Cancelled));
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

    assert_eq!(first, (Ok(StopReason::MaxTokens), vec!["b".to_owned(); 3]));
    assert_eq!(second, first);
}

#[test]
fn the_context_window_is_capped_at_the_length_the_model_was_trained_on() {
    let (_folder, model) = tiny_model(Writes::Letter('a'));
    let mut engine = engine();
    engine.load_model(&model).unwrap();
    // One token per byte: with the template's markers, more than the 64
    // tokens the model was trained on.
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

    assert_eq!(outcome, Ok(StopReason::FullContext(64)));
    assert_eq!(chunks.len(), TRAINED_CONTEXT - 39);
}

#[test]
fn a_smaller_context_window_than_the_model_s_is_kept() {
    let (_folder, model) = tiny_model(Writes::Letter('a'));
    let settings = CandleSettings {
        context_size: NonZeroU32::new(40),
    };
    let mut engine = CandleEngine::new(
        settings,
        Box::new(FakeSystemMemory::unknown()),
        Box::new(FakeClock::default()),
    );
    engine.load_model(&model).unwrap();
    let messages = [Message::new(Role::User, "y".repeat(20)).unwrap()];

    let (_, chunks) = generate(&mut engine, &messages, deterministic(200), usize::MAX);

    assert_eq!(chunks.len(), 40 - 39);
}

/// The end of a template that has the model think, unless it is told not
/// to, as Qwen3's and DeepSeek-R1's do together.
const THINKER: &str = "{% for m in messages %}{{ m.reasoning_content }}{{ m.content }}{% endfor %}\
     {% if enable_thinking is defined and enable_thinking is false %}{% else %}<think>\n{% endif %}";

/// An engine with a tiny model of this template, which always writes 'a'.
fn engine_with_template(template: &str) -> (TempDir, CandleEngine) {
    let folder = TempDir::new().unwrap();
    let path = folder.path().join("model");
    let model = write_tiny_model_with_template(&path, Writes::Letter('a'), template);
    let mut engine = engine();
    engine.load_model(&model).unwrap();
    (folder, engine)
}

/// The parts of a reply, and why it ended.
fn reply_to(
    engine: &mut CandleEngine,
    messages: &[Message],
    params: GenerationParams,
) -> (Reply, StopReason) {
    let mut reply = Reply::default();
    let reason = engine.generate(messages, params, &mut |part, chunk| {
        reply.add(part, chunk);
        NextStep::GoOn
    });
    (reply, reason.unwrap())
}

#[test]
fn a_model_thinks_unless_it_is_told_not_to() {
    let (_folder, mut engine) = engine_with_template(THINKER);
    let at_once = GenerationParams {
        thinking: ThinkingChoice {
            enabled: false,
            ..ThinkingChoice::default()
        },
        ..deterministic(3)
    };

    let (thinking, _) = reply_to(&mut engine, &hello(), deterministic(3));
    let (not_thinking, _) = reply_to(&mut engine, &hello(), at_once);

    assert_eq!((&*thinking.reasoning, &*thinking.answer), ("aaa", ""));
    assert_eq!(not_thinking, "aaa".into());
}

#[test]
fn what_can_be_asked_of_the_model_is_what_its_template_obeys() {
    let (_folder, thinker) = engine_with_template(THINKER);
    let (_other, plain) = engine_with_template("{{ messages[0].content }}");

    assert_eq!(
        thinker.thinking_controls(),
        ThinkingControls {
            can_be_turned_off: true,
            can_be_ended: false,
            efforts: Vec::new(),
        }
    );
    assert_eq!(plain.thinking_controls(), ThinkingControls::default());
    assert_eq!(engine().thinking_controls(), ThinkingControls::default());
}

#[test]
fn a_reply_that_goes_on_stays_in_the_part_it_was_cut_in() {
    let (_folder, mut engine) = engine_with_template(THINKER);
    let mut rest_of = |reasoning: &str, answer: &str| {
        let start = Reply {
            reasoning: reasoning.to_owned(),
            answer: answer.to_owned(),
        };
        let cut = Message::reply(start, Some(Interruption::MaxTokens(3))).unwrap();
        let messages = [hello().to_vec(), vec![cut]].concat();
        reply_to(&mut engine, &messages, deterministic(2)).0
    };

    let in_its_reasoning = rest_of("aaa", "");
    let in_its_answer = rest_of("aaa", "aa");

    assert_eq!(in_its_reasoning.reasoning, "aa");
    assert_eq!(in_its_reasoning.answer, "");
    assert_eq!(in_its_answer, "aa".into());
}

#[test]
fn an_earlier_reasoning_is_left_out_when_the_reply_would_lack_room() {
    let (_folder, mut engine) = engine_with_template(THINKER);
    let earlier = Reply {
        reasoning: "r".repeat(40),
        answer: "Hi".to_owned(),
    };
    let messages = [
        hello().to_vec(),
        vec![Message::reply(earlier, None).unwrap()],
        hello().to_vec(),
    ]
    .concat();
    // One token per byte: 5 + 40 + 2 + 5 + 8 = 60 of 64 with the reasoning,
    // whatever the reply; 20 without.
    let mut room_for = |max_tokens: u32| {
        let (reply, reason) = reply_to(&mut engine, &messages, deterministic(max_tokens));
        (reply.reasoning.len(), reason)
    };

    assert_eq!(room_for(4), (4, StopReason::MaxTokens));
    assert_eq!(room_for(44), (44, StopReason::MaxTokens));
    assert_eq!(room_for(45), (44, StopReason::FullContext(64)));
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
    // Enough with the memory the model loaded is thought to give back.
    let given_back = engine.held_bytes();
    available.store(least_memory_for(&model) - given_back, Ordering::SeqCst);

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
    let lacking = least_memory_for(&model) - engine.held_bytes();
    available.store(lacking, Ordering::SeqCst);
    assert_eq!(engine.check_model(&model, 0), Ok(()));
    available.store(lacking - 1, Ordering::SeqCst);
    assert!(engine.check_model(&model, 0).is_err());
}

#[test]
fn a_model_loads_when_the_system_does_not_say_how_much_memory_it_has_to_spare() {
    let (_folder, model) = tiny_model(Writes::Letter('a'));
    let mut engine = engine_with_memory(FakeSystemMemory::unknown());

    assert_eq!(engine.load_model(&model), Ok(()));
}

/// The memory held by a tiny model that runs in F16.
fn bytes_in_f16() -> u64 {
    let (_folder, model) = tiny_model(Writes::Letter('a'));
    let mut engine = engine();
    engine.load_model(&model).unwrap();
    engine.held_bytes()
}

/// The least memory in which `model` is accepted, before its weights load.
fn least_memory_for(model: &ModelDescriptor) -> u64 {
    let refused = engine_with_memory(FakeSystemMemory::with_available(1)).check_model(model, 0);
    let Err(InferenceError::Unusable {
        reason: Reason::TooLarge(Some(shortage)),
        ..
    }) = refused
    else {
        panic!("{refused:?}");
    };
    shortage.needed_bytes
}

#[test]
fn between_two_replies_a_model_holds_its_weights_alone() {
    let (_folder, model) = tiny_model(Writes::Letter('a'));

    // What it needs counts a conversation too: 64 tokens of 4 kB each.
    assert!(least_memory_for(&model) > bytes_in_f16() + 200_000);
}

/// A tiny model trained on conversations of 100,000 tokens.
fn long_reader(when: Option<OutgrowsF16>) -> (TempDir, ModelDescriptor) {
    let (folder, model) = match when {
        None => tiny_model(Writes::Letter('a')),
        Some(when) => tiny_model_outgrowing_f16(when),
    };
    let long = r#""max_position_embeddings": 100000"#;
    let config = support::CONFIG.replace(r#""max_position_embeddings": 64"#, long);
    fs::write(model.path().join("config.json"), config).unwrap();
    (folder, model)
}

/// The settings `model` loads with, on this computer.
fn settings_with(memory: FakeSystemMemory, model: &ModelDescriptor) -> ModelSettings {
    let mut engine = engine_with_memory(memory);
    engine.load_model(model).unwrap();
    engine.settings().unwrap()
}

#[test]
fn each_model_gets_the_longest_window_that_suits_it_and_the_computer() {
    let (_folder, model) = long_reader(None);
    let least = least_memory_for(&model);
    let window = |available: u64| {
        let memory = FakeSystemMemory::with_available(available).out_of(1 << 30);
        let settings = settings_with(memory, &model);
        assert_eq!(settings.trained_tokens, Some(100_000));
        settings.context_tokens
    };

    assert_eq!(window(u64::MAX), 100_000);
    // Room for the shortest window without a margin, then with it, then for
    // twice as long a conversation.
    assert_eq!(window(least), 16_384);
    assert_eq!(window(least + (1 << 30)), 16_384);
    let longer = window(least * 2 + (1 << 30));
    assert!((32_768..100_000).contains(&longer), "{longer}");
}

#[test]
fn a_model_that_needs_f32_gets_a_shorter_window_in_the_same_memory() {
    let (_folder, model) = long_reader(None);
    let (_other, wide) = long_reader(Some(OutgrowsF16::Always));
    let available = least_memory_for(&model) * 4 + (1 << 30);
    let window = |model| {
        let memory = FakeSystemMemory::with_available(available).out_of(1 << 30);
        settings_with(memory, model).context_tokens
    };

    let (in_f16, in_f32) = (window(&model), window(&wide));

    assert!(
        in_f32 * 19 / 10 < in_f16 && in_f16 < in_f32 * 21 / 10,
        "{in_f16}, {in_f32}"
    );
}

#[test]
fn a_conversation_of_several_blocks_is_read_whole() {
    let (_folder, model) = long_reader(None);
    let mut engine = engine();
    engine.load_model(&model).unwrap();
    let long = [Message::new(Role::User, "x".repeat(1_000)).unwrap()];

    let (outcome, chunks) = generate(&mut engine, &long, deterministic(3), usize::MAX);

    assert_eq!(outcome, Ok(StopReason::MaxTokens));
    assert_eq!(chunks, ["a", "a", "a"]);
}

#[test]
fn a_conversation_is_counted_as_the_model_reads_it_even_past_the_window() {
    let (_folder, model) = tiny_model(Writes::Letter('a'));
    let mut engine = engine();
    engine.load_model(&model).unwrap();
    let mut count = |length: usize| {
        let messages = [Message::new(Role::User, "y".repeat(length)).unwrap()];
        engine.count_tokens(&messages, deterministic(5))
    };

    // The template's marks take 19 tokens, a byte of the message one each.
    assert_eq!(count(20), Ok(39));
    assert_eq!(count(500), Ok(519));
}

#[test]
fn an_earlier_reasoning_counts_only_when_the_model_will_read_it() {
    let (_folder, mut engine) = engine_with_template(THINKER);
    let earlier = Reply {
        reasoning: "r".repeat(40),
        answer: "Hi".to_owned(),
    };
    let messages = [
        hello().to_vec(),
        vec![Message::reply(earlier, None).unwrap()],
        hello().to_vec(),
    ]
    .concat();

    assert_eq!(engine.count_tokens(&messages, deterministic(4)), Ok(60));
    assert_eq!(engine.count_tokens(&messages, deterministic(5)), Ok(20));
}

#[test]
fn the_settings_of_a_model_say_where_each_one_comes_from() {
    let (_folder, model) = tiny_model(Writes::Letter('a'));
    fs::write(
        model.path().join("generation_config.json"),
        r#"{"eos_token_id": 257, "temperature": 0.7, "top_k": 20}"#,
    )
    .unwrap();

    let settings = settings_with(FakeSystemMemory::unknown(), &model);

    let shown: Vec<_> = settings
        .sampling
        .iter()
        .map(|shown| (shown.setting, shown.source))
        .collect();
    assert_eq!(
        shown,
        [
            (SamplingSetting::Temperature, SettingSource::Model),
            (SamplingSetting::TopK, SettingSource::Model),
            (SamplingSetting::TopP, SettingSource::Default),
        ]
    );
    assert!(!settings.reasons);
    let (_other, thinker) = engine_with_template(THINKER);
    assert!(thinker.settings().unwrap().reasons);
}

fn tiny_model_outgrowing_f16(when: OutgrowsF16) -> (TempDir, ModelDescriptor) {
    let folder = TempDir::new().unwrap();
    let path = folder.path().join("model");
    let model = write_tiny_model_outgrowing_f16(&path, Writes::Letter('a'), when);
    (folder, model)
}

#[test]
fn a_model_whose_numbers_outgrow_f16_runs_in_f32_and_counts_its_memory() {
    let (_folder, model) = tiny_model_outgrowing_f16(OutgrowsF16::Always);
    let mut engine = engine();

    engine.load_model(&model).unwrap();

    let (outcome, chunks) = generate(&mut engine, &hello(), deterministic(3), usize::MAX);
    assert_eq!(outcome, Ok(StopReason::MaxTokens));
    assert_eq!(chunks, ["a", "a", "a"]);
    let in_f16 = bytes_in_f16();
    assert!(
        engine.held_bytes() > in_f16 * 3 / 2,
        "{} bytes, {in_f16} in F16",
        engine.held_bytes()
    );
}

#[test]
fn a_model_that_needs_f32_is_refused_when_only_f16_would_fit() {
    let (_folder, model) = tiny_model_outgrowing_f16(OutgrowsF16::Always);
    let in_f16 = least_memory_for(&model);
    let mut engine = engine_with_memory(FakeSystemMemory::with_available(in_f16));

    let refused = engine.load_model(&model);

    assert!(
        matches!(
            refused,
            Err(InferenceError::Unusable {
                reason: Reason::TooLarge(Some(MemoryShortage {
                    needed_bytes,
                    available_bytes,
                })),
                details: None,
            }) if needed_bytes > in_f16 && available_bytes == in_f16
        ),
        "{refused:?}"
    );
    assert_eq!(engine.loaded_model(), None);
}

#[test]
fn a_reply_whose_numbers_outgrow_f16_fails_instead_of_being_gibberish() {
    // The first try, as the model loads, cannot meet every conversation.
    let (_folder, model) = tiny_model_outgrowing_f16(OutgrowsF16::Reading('Z'));
    let mut engine = engine();
    engine.load_model(&model).unwrap();
    let message = [Message::new(Role::User, "Z").unwrap()];

    let (outcome, chunks) = generate(&mut engine, &message, deterministic(3), usize::MAX);

    assert!(
        matches!(&outcome, Err(InferenceError::EngineFailure(text)) if text.contains("too large")),
        "{outcome:?}"
    );
    assert!(chunks.is_empty(), "{chunks:?}");
    let (outcome, chunks) = generate(&mut engine, &hello(), deterministic(3), usize::MAX);
    assert_eq!(outcome, Ok(StopReason::MaxTokens));
    assert_eq!(chunks, ["a", "a", "a"]);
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
