//! The contract of [`InferenceEngine`]: what any engine must do, whatever
//! library runs its models. Each function is one rule; it takes a bench
//! ([`EngineBench`]) that gives it a fresh engine and the models to load in
//! it, and fails loudly when the rule is broken. Run them all with
//! [`inference_engine_contract!`].
//!
//! Some rules need a model that really chats ([`EngineBench::chat_model`]).
//! An adapter whose chat model is a large file on the developer's disk
//! marks those rules `#[ignore]` through the macro, and runs them on
//! demand.
//!
//! [`inference_engine_contract!`]: crate::inference_engine_contract

// This module is test code that ships in the library, behind the
// `test-support` feature, so that other crates can run it. Clippy only
// treats `#[test]` functions as tests; here too, failing loudly is the point.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::collections::HashSet;

use libria_domain::{
    GenerationParams, MaxTokens, Message, ModelDescriptor, ReplyPart, Role, Seed, Temperature,
};

use crate::ports::{InferenceEngine, InferenceError, NextStep, StopReason};

/// How many tokens the context window of a bench's engine holds: room for
/// a short question and its answer, not for a conversation of 1,200 words.
pub const CONTEXT_WINDOW_TOKENS: u32 = 512;

/// What an engine under contract gives the rules: fresh engines, and
/// models to load in them.
pub trait EngineBench {
    /// The engine under contract.
    type Engine: InferenceEngine;

    /// A fresh engine with no model loaded, whose context window holds
    /// [`CONTEXT_WINDOW_TOKENS`] tokens.
    fn engine(&mut self) -> Self::Engine;

    /// A chat model the engine runs, which does not think before it
    /// answers: it knows that Paris is the capital of France, answers a
    /// short question in French, accents included, in fewer than 200
    /// tokens, and counts as far as it is asked to.
    fn chat_model(&mut self) -> ModelDescriptor;

    /// A model in a format the engine runs, where nothing is on disk.
    fn missing_model(&mut self) -> ModelDescriptor;

    /// A model in a format the engine runs, whose files are there but
    /// damaged, so that it cannot be loaded.
    fn damaged_model(&mut self) -> ModelDescriptor;

    /// A model in a format the engine does not run.
    fn foreign_model(&mut self) -> ModelDescriptor;
}

/// Writes one `#[test]` per rule of the [`InferenceEngine`] contract, each
/// run on a fresh bench made by `$new_bench`: a function or closure that
/// takes no argument and gives an [`EngineBench`]. Invoke it in a test
/// module of the crate that implements the port:
///
/// ```ignore
/// mod contract {
///     libria_application::inference_engine_contract!(MyBench::new);
/// }
/// ```
///
/// The rules that load the bench's chat model get the attributes given
/// after `chat_model_rules`, such as `#[ignore]` when that model is a large
/// file only some machines have:
///
/// ```ignore
/// libria_application::inference_engine_contract!(
///     MyBench::new,
///     chat_model_rules: [#[ignore = "needs a real model"]],
/// );
/// ```
// The rules are listed by name and each one calls the function of the same
// name in this module: every new rule must be added to one of the lists.
#[macro_export]
macro_rules! inference_engine_contract {
    ($new_bench:expr) => {
        $crate::inference_engine_contract!($new_bench, chat_model_rules: []);
    };
    ($new_bench:expr, chat_model_rules: [$(#[$chat_model_meta:meta])*] $(,)?) => {
        $crate::inference_engine_contract!(@rules $new_bench; [];
            a_new_engine_has_no_model_loaded,
            a_reply_asked_before_any_load_is_refused,
            without_a_model_there_are_no_settings_and_nothing_to_count,
            checking_a_missing_model_is_refused_as_not_found,
            loading_a_missing_model_is_refused_as_not_found,
            loading_a_damaged_model_fails_and_leaves_no_model,
            loading_a_model_in_a_format_it_does_not_run_is_unsupported,
            unloading_an_engine_with_no_model_does_nothing,
        );
        $crate::inference_engine_contract!(@rules $new_bench; [$(#[$chat_model_meta])*];
            a_loaded_model_is_reported_as_it_was_described,
            a_reply_is_streamed_in_whole_characters_and_ends_on_its_own,
            a_reply_stops_as_soon_as_the_caller_says_so,
            a_reply_stops_at_max_tokens,
            a_reply_that_fills_the_context_window_says_so,
            a_reply_cut_short_goes_on_where_it_stopped,
            a_conversation_longer_than_the_context_window_is_refused,
            the_settings_of_the_model_loaded_give_its_window,
            counting_a_conversation_tells_whether_it_fits_in_the_window,
            checking_a_model_changes_nothing,
            loading_a_missing_model_keeps_the_model_loaded,
            loading_a_model_replaces_the_one_loaded_before,
            unloading_frees_the_model_and_replies_are_refused,
        );
    };
    // `$attributes` is taken as one token tree, `[...]`, and opened in
    // `@rule`: a macro cannot repeat it once per rule otherwise, since it
    // repeats a different number of times than the rules.
    (@rules $new_bench:expr; $attributes:tt; $($rule:ident),+ $(,)?) => {
        $(
            $crate::inference_engine_contract!(@rule $new_bench; $attributes; $rule);
        )+
    };
    (@rule $new_bench:expr; [$(#[$meta:meta])*]; $rule:ident) => {
        $(#[$meta])*
        #[test]
        fn $rule() {
            $crate::contract::inference_engine::$rule(($new_bench)());
        }
    };
}

fn user(text: &str) -> Message {
    Message::new(Role::User, text).unwrap()
}

/// Reproducible settings: temperature 0 always picks the likeliest token.
fn deterministic(max_tokens: u32) -> GenerationParams {
    GenerationParams {
        temperature: Some(Temperature::new(0.0).unwrap()),
        max_tokens: MaxTokens::new(max_tokens).unwrap(),
        seed: Seed::fixed(42).unwrap(),
        ..GenerationParams::default()
    }
}

/// A question the chat model answers briefly, in French.
fn short_question() -> [Message; 2] {
    [
        Message::new(Role::System, "Tu réponds en français.").unwrap(),
        user(
            "En une phrase complète : quelle est la capitale de la France, et pourquoi est-elle célèbre ?",
        ),
    ]
}

/// A request the chat model answers at length.
fn long_story() -> [Message; 1] {
    [user("Write a long story about a lighthouse keeper.")]
}

/// A request the chat model answers by counting up to `last`.
fn count_to(last: u32) -> Message {
    user(&format!(
        "Count from 1 to {last}, separated by commas, without stopping."
    ))
}

/// Runs a generation and returns its outcome and every chunk received.
/// `keep_going` sees the chunks received so far and says whether to go on.
fn generate(
    engine: &mut impl InferenceEngine,
    messages: &[Message],
    params: GenerationParams,
    keep_going: impl Fn(&[String]) -> bool,
) -> (Result<StopReason, InferenceError>, Vec<String>) {
    let mut chunks = Vec::new();
    let outcome = engine.generate(messages, params, &mut |part, chunk| {
        assert_eq!(part, ReplyPart::Answer, "this model does not think");
        chunks.push(chunk.to_owned());
        if keep_going(&chunks) {
            NextStep::GoOn
        } else {
            NextStep::Stop
        }
    });
    (outcome, chunks)
}

/// A fresh engine with the bench's chat model loaded.
fn engine_with_chat_model<B: EngineBench>(bench: &mut B) -> B::Engine {
    let mut engine = bench.engine();
    let model = bench.chat_model();
    engine.load_model(&model).unwrap();
    engine
}

/// A new engine holds no model.
pub fn a_new_engine_has_no_model_loaded(mut bench: impl EngineBench) {
    assert_eq!(bench.engine().loaded_model(), None);
}

/// Before any model is loaded, a reply is refused with
/// [`InferenceError::NoModelLoaded`], and no chunk is handed over.
pub fn a_reply_asked_before_any_load_is_refused(mut bench: impl EngineBench) {
    let mut engine = bench.engine();

    let (outcome, chunks) = generate(&mut engine, &short_question(), deterministic(16), |_| true);

    assert_eq!(outcome, Err(InferenceError::NoModelLoaded));
    assert_eq!(chunks, Vec::<String>::new());
}

/// Before any model is loaded there are no settings, and no words to count
/// tokens with.
pub fn without_a_model_there_are_no_settings_and_nothing_to_count(mut bench: impl EngineBench) {
    let mut engine = bench.engine();

    assert_eq!(engine.settings(), None);
    assert_eq!(
        engine.count_tokens(&short_question(), deterministic(16)),
        Err(InferenceError::NoModelLoaded)
    );
}

/// A model where nothing is on disk is refused with
/// [`InferenceError::ModelNotFound`] without trying to load it.
pub fn checking_a_missing_model_is_refused_as_not_found(mut bench: impl EngineBench) {
    let engine = bench.engine();
    let missing = bench.missing_model();

    assert_eq!(
        engine.check_model(&missing, 0),
        Err(InferenceError::ModelNotFound)
    );
}

/// A model where nothing is on disk is refused with
/// [`InferenceError::ModelNotFound`], and nothing is loaded.
pub fn loading_a_missing_model_is_refused_as_not_found(mut bench: impl EngineBench) {
    let mut engine = bench.engine();
    let missing = bench.missing_model();

    assert_eq!(
        engine.load_model(&missing),
        Err(InferenceError::ModelNotFound)
    );
    assert_eq!(engine.loaded_model(), None);
}

/// A damaged model fails to load, whatever the reason given, and leaves
/// the engine without a model, refusing to reply.
pub fn loading_a_damaged_model_fails_and_leaves_no_model(mut bench: impl EngineBench) {
    let mut engine = bench.engine();
    let damaged = bench.damaged_model();

    let loaded = engine.load_model(&damaged);
    let (reply, _) = generate(&mut engine, &short_question(), deterministic(16), |_| true);

    assert!(loaded.is_err(), "a damaged model loaded");
    assert_eq!(engine.loaded_model(), None);
    assert_eq!(reply, Err(InferenceError::NoModelLoaded));
}

/// A model in a format the engine does not run is refused with
/// [`InferenceError::UnsupportedFormat`], and nothing is loaded.
pub fn loading_a_model_in_a_format_it_does_not_run_is_unsupported(mut bench: impl EngineBench) {
    let mut engine = bench.engine();
    let foreign = bench.foreign_model();

    assert_eq!(
        engine.load_model(&foreign),
        Err(InferenceError::UnsupportedFormat)
    );
    assert_eq!(engine.loaded_model(), None);
}

/// Unloading when no model is loaded is not an error: there is nothing to
/// free.
pub fn unloading_an_engine_with_no_model_does_nothing(mut bench: impl EngineBench) {
    let mut engine = bench.engine();

    engine.unload_model();

    assert_eq!(engine.loaded_model(), None);
    assert_eq!(engine.held_bytes(), 0);
}

/// Once loaded, a model is reported exactly as it was described.
pub fn a_loaded_model_is_reported_as_it_was_described(mut bench: impl EngineBench) {
    let mut engine = bench.engine();
    let model = bench.chat_model();

    assert_eq!(engine.load_model(&model), Ok(()));
    assert_eq!(engine.loaded_model(), Some(&model));
}

/// A reply comes in several chunks, as soon as each exists. No chunk cuts
/// a character in two, accents included, which take several bytes. The
/// reply answers the question, so the engine laid out the conversation
/// the way the model reads it, and ends when the model says it is done,
/// which the engine tells ([`StopReason::Finished`]).
pub fn a_reply_is_streamed_in_whole_characters_and_ends_on_its_own(mut bench: impl EngineBench) {
    let mut engine = engine_with_chat_model(&mut bench);
    let max_tokens = 200;

    let (outcome, chunks) = generate(
        &mut engine,
        &short_question(),
        deterministic(max_tokens),
        |_| true,
    );

    assert_eq!(outcome, Ok(StopReason::Finished));
    let reply = chunks.concat();
    assert!(
        chunks.len() > 1,
        "expected a streamed reply, got {chunks:?}"
    );
    assert!(reply.contains("Paris"), "unexpected reply: {reply:?}");
    // Without accents, the reply would not show whether characters are cut.
    assert!(!reply.is_ascii(), "expected accented characters: {reply:?}");
    // Every chunk is a &str, so valid UTF-8 by type; a character cut between
    // two tokens would still show up here as a replacement character.
    assert!(!reply.contains('\u{FFFD}'), "damaged text: {reply:?}");
    // Each token gives at most one chunk, so fewer chunks than max_tokens
    // means the model stopped by itself.
    assert!(
        chunks.len() < max_tokens as usize,
        "never stopped: {reply:?}"
    );
}

/// The engine stops as soon as the caller says so, hands over no other
/// chunk, and ends with [`StopReason::Cancelled`]: being stopped is a normal
/// end, not an error.
pub fn a_reply_stops_as_soon_as_the_caller_says_so(mut bench: impl EngineBench) {
    let mut engine = engine_with_chat_model(&mut bench);

    let (outcome, chunks) = generate(&mut engine, &long_story(), deterministic(200), |chunks| {
        chunks.len() < 3
    });

    assert_eq!(outcome, Ok(StopReason::Cancelled));
    assert_eq!(chunks.len(), 3, "chunks received: {chunks:?}");
}

/// A reply ends, with [`StopReason::MaxTokens`], once it holds `max_tokens`
/// tokens: at most one chunk each.
pub fn a_reply_stops_at_max_tokens(mut bench: impl EngineBench) {
    let mut engine = engine_with_chat_model(&mut bench);

    let (outcome, chunks) = generate(&mut engine, &long_story(), deterministic(5), |_| true);

    assert_eq!(outcome, Ok(StopReason::MaxTokens));
    assert!(
        (1..=5).contains(&chunks.len()),
        "chunks received: {chunks:?}"
    );
}

/// A reply that may have more tokens than the context window has room for
/// ends once the window is full, with [`StopReason::FullContext`] and the
/// window's size: it is not finished, and cannot go on.
pub fn a_reply_that_fills_the_context_window_says_so(mut bench: impl EngineBench) {
    let mut engine = engine_with_chat_model(&mut bench);
    let params = deterministic(4 * CONTEXT_WINDOW_TOKENS);

    let (outcome, chunks) = generate(&mut engine, &[count_to(400)], params, |_| true);

    assert_eq!(
        outcome,
        Ok(StopReason::FullContext(CONTEXT_WINDOW_TOKENS)),
        "after {} chunks",
        chunks.len()
    );
}

/// When the last message is a reply of the model, the engine goes on with
/// it: only what follows is handed over, as if it had never been cut.
pub fn a_reply_cut_short_goes_on_where_it_stopped(mut bench: impl EngineBench) {
    let mut engine = engine_with_chat_model(&mut bench);
    let cut = Message::new(Role::Assistant, "1, 2, 3, 4, 5, 6,").unwrap();

    let (outcome, chunks) = generate(
        &mut engine,
        &[count_to(400), cut],
        deterministic(12),
        |_| true,
    );

    assert_eq!(outcome, Ok(StopReason::MaxTokens));
    let rest = chunks.concat();
    assert!(rest.trim_start().starts_with("7, 8,"), "went on: {rest:?}");
}

/// A conversation that does not fit in the context window is refused with
/// [`InferenceError::ContextTooLong`] before any chunk.
pub fn a_conversation_longer_than_the_context_window_is_refused(mut bench: impl EngineBench) {
    let mut engine = engine_with_chat_model(&mut bench);
    // 1,200 words, more than CONTEXT_WINDOW_TOKENS tokens in any tokenizer.
    let messages = [user(&"This sentence is far too long. ".repeat(200))];

    let (outcome, chunks) = generate(&mut engine, &messages, deterministic(16), |_| true);

    assert_eq!(outcome, Err(InferenceError::ContextTooLong));
    assert_eq!(chunks, Vec::<String>::new());
}

/// The settings are those of the model loaded: the window opened for it, and
/// one value for each sampling setting shown.
pub fn the_settings_of_the_model_loaded_give_its_window(mut bench: impl EngineBench) {
    let mut engine = engine_with_chat_model(&mut bench);

    let settings = engine.settings().unwrap();
    engine.unload_model();

    assert_eq!(settings.context_tokens, CONTEXT_WINDOW_TOKENS);
    assert!(!settings.reasons, "this model does not think");
    let shown: HashSet<_> = settings
        .sampling
        .iter()
        .map(|shown| shown.setting)
        .collect();
    assert_eq!(shown.len(), settings.sampling.len(), "{settings:?}");
    assert_eq!(engine.settings(), None);
}

/// The count grows with the conversation, and says before the reply what
/// the engine will find: one that leaves no room is refused. Counting writes
/// nothing: the model still replies.
pub fn counting_a_conversation_tells_whether_it_fits_in_the_window(mut bench: impl EngineBench) {
    let mut engine = engine_with_chat_model(&mut bench);
    let params = deterministic(5);
    let too_long = [user(&"This sentence is far too long. ".repeat(200))];

    let short = engine.count_tokens(&long_story(), params).unwrap();
    let longer = engine.count_tokens(&short_question(), params).unwrap();
    let past_the_window = engine.count_tokens(&too_long, params).unwrap();

    assert!(short > 0);
    assert!(longer > short, "{longer} tokens after {short}");
    assert!(longer < CONTEXT_WINDOW_TOKENS, "{longer} tokens");
    assert!(past_the_window > CONTEXT_WINDOW_TOKENS);
    let (outcome, _) = generate(&mut engine, &long_story(), params, |_| true);
    assert_eq!(outcome, Ok(StopReason::MaxTokens));
}

/// A check loads nothing and lets nothing go, whatever it finds: the model
/// loaded still replies. A model that loads passes it, and the engine says
/// what the model loaded takes.
pub fn checking_a_model_changes_nothing(mut bench: impl EngineBench) {
    let mut engine = engine_with_chat_model(&mut bench);
    let chat_model = bench.chat_model();
    let missing = bench.missing_model();

    assert_eq!(engine.check_model(&chat_model, 0), Ok(()));
    assert_eq!(
        engine.check_model(&missing, 0),
        Err(InferenceError::ModelNotFound)
    );

    assert_eq!(engine.loaded_model(), Some(&chat_model));
    assert!(engine.held_bytes() > 0, "the model takes no memory");
    let (outcome, _) = generate(&mut engine, &long_story(), deterministic(5), |_| true);
    assert_eq!(outcome, Ok(StopReason::MaxTokens));
}

/// A model where nothing is on disk is refused before the model loaded
/// is let go, so it stays loaded.
pub fn loading_a_missing_model_keeps_the_model_loaded(mut bench: impl EngineBench) {
    let mut engine = engine_with_chat_model(&mut bench);
    let loaded = bench.chat_model();
    let missing = bench.missing_model();

    assert_eq!(
        engine.load_model(&missing),
        Err(InferenceError::ModelNotFound)
    );
    assert_eq!(engine.loaded_model(), Some(&loaded));
}

/// A model loaded after another takes its place: it is the one reported,
/// and the one that replies.
pub fn loading_a_model_replaces_the_one_loaded_before(mut bench: impl EngineBench) {
    let mut engine = engine_with_chat_model(&mut bench);
    let chat_model = bench.chat_model();
    let renamed =
        ModelDescriptor::new("Another name", chat_model.path(), chat_model.format()).unwrap();

    assert_eq!(engine.load_model(&renamed), Ok(()));
    let (outcome, chunks) = generate(&mut engine, &long_story(), deterministic(5), |_| true);

    assert_eq!(engine.loaded_model(), Some(&renamed));
    assert_eq!(outcome, Ok(StopReason::MaxTokens));
    assert!(!chunks.is_empty(), "no reply after the second load");
}

/// Unloading lets the model go: none is reported, and replies are refused
/// with [`InferenceError::NoModelLoaded`] until another one loads.
pub fn unloading_frees_the_model_and_replies_are_refused(mut bench: impl EngineBench) {
    let mut engine = engine_with_chat_model(&mut bench);

    engine.unload_model();
    let (outcome, chunks) = generate(&mut engine, &short_question(), deterministic(16), |_| true);

    assert_eq!(engine.loaded_model(), None);
    assert_eq!(outcome, Err(InferenceError::NoModelLoaded));
    assert_eq!(chunks, Vec::<String>::new());
}
