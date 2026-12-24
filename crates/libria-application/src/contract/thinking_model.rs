//! The part of the [`InferenceEngine`] contract that needs a model that
//! thinks before it answers. Each function is one rule; it takes an engine
//! that holds such a model, whatever its marks and its chat template, and
//! fails loudly when the rule is broken. One test runs them all, with
//! [`every_rule`], since such models are long to load.

// This module is test code that ships in the library, behind the
// `test-support` feature, so that other crates can run it. Clippy only
// treats `#[test]` functions as tests; here too, failing loudly is the point.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use libria_domain::{
    GenerationParams, Interruption, MaxTokens, Message, ReasoningEffort, Reply, ReplyPart, Role,
    Seed, Temperature, ThinkingChoice,
};

use crate::ports::{InferenceEngine, NextStep, StopReason};

/// Runs every rule on `engine`. Those on something its model cannot be
/// asked, it says it cannot, are not run.
pub fn every_rule(engine: &mut dyn InferenceEngine) {
    let controls = engine.thinking_controls();
    every_effort_offered_is_accepted(engine, &controls.efforts);
    the_reasoning_comes_first_then_the_answer_without_any_mark(engine);
    a_reply_cut_in_its_reasoning_goes_on_from_there(engine);
    a_reply_cut_in_its_answer_goes_on_without_thinking_again(engine);
    if controls.can_be_turned_off {
        told_not_to_think_the_model_only_answers(engine);
    }
    if controls.can_be_ended {
        asked_to_end_its_reasoning_the_model_answers(engine);
        a_reasoning_that_takes_half_the_reply_ends_there(engine);
    }
}

fn question() -> Message {
    Message::new(Role::User, "How much is 17 + 25? Answer briefly.").unwrap()
}

/// The least random reply, after the hardest reasoning: a model compressed to
/// 1 bit, asked for a low effort, may stop without a word.
fn params(max_tokens: u32) -> GenerationParams {
    GenerationParams {
        thinking: ThinkingChoice {
            effort: ReasoningEffort::High,
            ..ThinkingChoice::default()
        },
        temperature: Some(Temperature::new(0.0).unwrap()),
        max_tokens: MaxTokens::new(max_tokens).unwrap(),
        seed: Seed::fixed(42).unwrap(),
        ..GenerationParams::default()
    }
}

/// The reply to `messages`, its parts, and why it ended. `next` says what
/// to do after each piece.
fn reply_to(
    engine: &mut dyn InferenceEngine,
    messages: &[Message],
    params: GenerationParams,
    next: NextStep,
) -> (Reply, StopReason) {
    let mut reply = Reply::default();
    let reason = engine
        .generate(messages, params, &mut |part, chunk| {
            assert!(
                part == ReplyPart::Answer || reply.answer.is_empty(),
                "the model thought again after {:?}: {chunk:?}",
                reply.answer
            );
            reply.add(part, chunk);
            next
        })
        .unwrap();
    for text in [&reply.reasoning, &reply.answer] {
        assert!(!text.contains("think>"), "a mark was left in {text:?}");
        assert!(!text.contains("<|"), "a mark was left in {text:?}");
    }
    (reply, reason)
}

/// The engine offers only the levels of effort its model takes.
pub fn every_effort_offered_is_accepted(
    engine: &mut dyn InferenceEngine,
    offered: &[ReasoningEffort],
) {
    for &effort in offered {
        let thinking = ThinkingChoice {
            effort,
            ..ThinkingChoice::default()
        };
        let short = GenerationParams {
            thinking,
            ..params(4)
        };
        let replied = engine.generate(&[question()], short, &mut |_, _| NextStep::GoOn);
        assert!(replied.is_ok(), "{effort:?}: {replied:?}");
    }
}

/// Every piece of the reasoning comes before the answer, each told apart,
/// and the marks between the two are in neither.
pub fn the_reasoning_comes_first_then_the_answer_without_any_mark(
    engine: &mut dyn InferenceEngine,
) {
    let (reply, reason) = reply_to(engine, &[question()], params(1_500), NextStep::GoOn);

    assert_eq!(reason, StopReason::Finished, "{reply:?}");
    assert!(!reply.reasoning.trim().is_empty(), "{reply:?}");
    assert!(reply.answer.contains("42"), "{reply:?}");
}

/// A reply cut while the model still thought goes on with that reasoning,
/// then answers.
pub fn a_reply_cut_in_its_reasoning_goes_on_from_there(engine: &mut dyn InferenceEngine) {
    let (start, reason) = reply_to(engine, &[question()], params(8), NextStep::GoOn);
    assert_eq!(reason, StopReason::MaxTokens);
    assert!(start.answer.is_empty(), "{start:?}");
    let cut = Message::reply(start, Some(Interruption::MaxTokens(8))).unwrap();

    let (rest, reason) = reply_to(engine, &[question(), cut], params(1_500), NextStep::GoOn);

    assert_eq!(reason, StopReason::Finished, "{rest:?}");
    assert!(!rest.reasoning.trim().is_empty(), "{rest:?}");
    assert!(rest.answer.contains("42"), "{rest:?}");
}

/// A reply cut in its answer goes on with that answer: its reasoning is
/// over.
pub fn a_reply_cut_in_its_answer_goes_on_without_thinking_again(engine: &mut dyn InferenceEngine) {
    let start = Reply {
        reasoning: "17 + 25 is 42.".to_owned(),
        answer: "The sum of 17 and 25 is".to_owned(),
    };
    let cut = Message::reply(start, Some(Interruption::MaxTokens(8))).unwrap();

    let (rest, _) = reply_to(engine, &[question(), cut], params(64), NextStep::GoOn);

    assert_eq!(rest.reasoning, "");
    assert!(rest.answer.contains("42"), "{rest:?}");
}

/// A model that can be told not to think answers at once.
pub fn told_not_to_think_the_model_only_answers(engine: &mut dyn InferenceEngine) {
    let at_once = GenerationParams {
        thinking: ThinkingChoice {
            enabled: false,
            ..ThinkingChoice::default()
        },
        ..params(256)
    };

    let (reply, _) = reply_to(engine, &[question()], at_once, NextStep::GoOn);

    assert_eq!(reply.reasoning, "");
    assert!(reply.answer.contains("42"), "{reply:?}");
}

/// A model that can be asked to end its reasoning does so soon after, even
/// asked from its first word, and answers.
pub fn asked_to_end_its_reasoning_the_model_answers(engine: &mut dyn InferenceEngine) {
    let (reply, _) = reply_to(engine, &[question()], params(512), NextStep::EndReasoning);

    let words = reply.reasoning.split_whitespace().count();
    assert!(words < 40, "it thought on: {reply:?}");
    assert!(!reply.answer.trim().is_empty(), "{reply:?}");
}

/// A model whose reasoning can be ended is not left to think for the whole of
/// a short reply: half of it goes to the answer.
pub fn a_reasoning_that_takes_half_the_reply_ends_there(engine: &mut dyn InferenceEngine) {
    let puzzle = Message::new(
        Role::User,
        "Prove in detail that the square root of 2 is irrational.",
    )
    .unwrap();

    let (reply, _) = reply_to(engine, &[puzzle], params(160), NextStep::GoOn);

    assert!(!reply.answer.trim().is_empty(), "{reply:?}");
}
