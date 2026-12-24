//! The contract of [`ConversationRepository`]: what any implementation
//! must do, whatever stores the conversations. Each function is one rule;
//! it takes a fresh, empty repository and fails loudly when the rule is
//! broken. Run them all with [`conversation_repository_contract!`].
//!
//! [`conversation_repository_contract!`]: crate::conversation_repository_contract

// This module is test code that ships in the library, behind the
// `test-support` feature, so that other crates can run it. Clippy only
// treats `#[test]` functions as tests; here too, failing loudly is the point.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use libria_domain::{
    Conversation, ConversationId, Interruption, ModelDescriptor, ModelFormat, ReasoningEffort,
    ReasoningLimit, Reply, ThinkingChoice, Timestamp, Title,
};
use uuid::Uuid;

use crate::ports::{ConversationRepository, ConversationSummary, RepositoryError};

/// Writes one `#[test]` per rule of the [`ConversationRepository`]
/// contract, each run on a fresh repository made by `$new_repository`: a
/// function or closure that takes no argument. Invoke it in a test module
/// of the crate that implements the port:
///
/// ```ignore
/// mod contract {
///     libria_application::conversation_repository_contract!(MyRepository::new);
/// }
/// ```
// The rules are listed by name and each one calls the function of the same
// name in this module: every new rule must be added to this list.
#[macro_export]
macro_rules! conversation_repository_contract {
    ($new_repository:expr) => {
        $crate::conversation_repository_contract!(@rules $new_repository;
            a_new_repository_holds_no_conversation,
            a_saved_conversation_loads_back_unchanged,
            each_way_a_reply_is_cut_loads_back_unchanged,
            a_conversation_without_optional_parts_loads_back_unchanged,
            a_conversation_saved_during_a_reply_loads_back_ready_for_the_next_message,
            message_texts_are_kept_exactly,
            saving_again_replaces_the_earlier_version,
            saving_a_version_with_fewer_messages_drops_the_others,
            conversations_are_kept_apart,
            loading_an_unknown_conversation_is_not_found,
            a_deleted_conversation_is_gone_and_the_others_stay,
            deleting_an_unknown_conversation_is_not_found,
            summaries_come_most_recently_updated_first,
            a_summary_carries_the_id_title_and_update_time,
        );
    };
    (@rules $new_repository:expr; $($rule:ident),+ $(,)?) => {
        $(
            #[test]
            fn $rule() {
                $crate::contract::conversation_repository::$rule(($new_repository)());
            }
        )+
    };
}

fn id(number: u128) -> ConversationId {
    ConversationId::from_uuid(Uuid::from_u128(number))
}

fn at(millis: i64) -> Timestamp {
    Timestamp::from_unix_millis(millis)
}

/// A conversation where the user wrote once, at `updated_at`.
fn conversation(number: u128, updated_at: i64) -> Conversation {
    let mut conversation = Conversation::new(id(number), at(0));
    conversation
        .add_user_message(format!("Message {number}"), at(updated_at))
        .unwrap();
    conversation
}

/// A conversation with every part a conversation can have: a system
/// prompt, a chosen title, the model used, a choice of its thinking, user
/// messages, a completed reply with its reasoning and an interrupted one.
fn full_conversation(number: u128) -> Conversation {
    let model =
        ModelDescriptor::new("Mistral 7B", "/models/mistral.gguf", ModelFormat::Gguf).unwrap();
    let mut conversation =
        Conversation::with_system_prompt(id(number), "Be brief.", at(1_000)).unwrap();
    conversation.rename(Title::new("Greetings").unwrap());
    conversation.record_model_used(&model);
    conversation.set_thinking(ThinkingChoice {
        enabled: false,
        effort: ReasoningEffort::High,
        limit: ReasoningLimit::Long,
    });
    conversation.add_user_message("Hello", at(2_000)).unwrap();
    conversation.start_reply().unwrap();
    let reply = Reply {
        reasoning: "A greeting.\n\nI greet back.".to_owned(),
        answer: "Hi!".to_owned(),
    };
    conversation.complete_reply(reply, at(3_000)).unwrap();
    conversation
        .add_user_message("Tell me a story", at(4_000))
        .unwrap();
    conversation.start_reply().unwrap();
    conversation
        .interrupt_reply("Once upon a", Interruption::Stopped, at(5_000))
        .unwrap();
    conversation
}

/// A new repository lists no conversation.
pub fn a_new_repository_holds_no_conversation(repository: impl ConversationRepository) {
    assert_eq!(repository.list_summaries(), Ok(vec![]));
}

/// A saved conversation loads back equal to what was saved, every part
/// included.
pub fn a_saved_conversation_loads_back_unchanged(mut repository: impl ConversationRepository) {
    let conversation = full_conversation(1);

    repository.save(&conversation).unwrap();

    assert_eq!(repository.load(id(1)), Ok(conversation));
}

/// Why a reply was cut loads back with it, the limit it met included, and
/// so does a reply cut while the model still thought, which has no answer.
pub fn each_way_a_reply_is_cut_loads_back_unchanged(mut repository: impl ConversationRepository) {
    let thinking = Reply {
        reasoning: "The user".to_owned(),
        answer: String::new(),
    };
    for (number, why) in [
        (1, Interruption::Stopped),
        (2, Interruption::MaxTokens(2_048)),
        (3, Interruption::FullContext(4_096)),
    ] {
        let mut conversation = conversation(number, 1_000);
        conversation.start_reply().unwrap();
        conversation
            .interrupt_reply(thinking.clone(), why, at(2_000))
            .unwrap();

        repository.save(&conversation).unwrap();

        assert_eq!(repository.load(id(number)), Ok(conversation));
    }
}

/// A conversation with no title, system prompt, model or message yet
/// loads back as it was, its empty parts still empty.
pub fn a_conversation_without_optional_parts_loads_back_unchanged(
    mut repository: impl ConversationRepository,
) {
    let conversation = Conversation::new(id(1), at(1_000));

    repository.save(&conversation).unwrap();

    assert_eq!(repository.load(id(1)), Ok(conversation));
}

/// A conversation saved while the model was replying loads back between
/// turns, without that reply, ready for the next message. The use cases
/// never save one in that state; but the reply could not go on after a
/// restart anyway, since whatever was writing it is gone, and a
/// conversation that stayed "replying" would refuse every message.
pub fn a_conversation_saved_during_a_reply_loads_back_ready_for_the_next_message(
    mut repository: impl ConversationRepository,
) {
    let between_turns = conversation(1, 10);
    let mut replying = between_turns.clone();
    replying.start_reply().unwrap();

    repository.save(&replying).unwrap();

    let mut loaded = repository.load(id(1)).unwrap();
    assert_eq!(loaded, between_turns);
    assert_eq!(loaded.add_user_message("Are you there?", at(20)), Ok(()));
}

/// Message texts come back byte for byte: outer spaces, line breaks,
/// quotes, accents and emoji included.
pub fn message_texts_are_kept_exactly(mut repository: impl ConversationRepository) {
    let texts = [
        "  indented code\n\tand a tab  ",
        "Ça va ? 👋 « oui »",
        "It's \"quoted\"; DROP TABLE messages; --",
    ];
    let mut conversation = Conversation::new(id(1), at(0));
    for text in texts {
        conversation.add_user_message(text, at(10)).unwrap();
    }

    repository.save(&conversation).unwrap();

    let loaded = repository.load(id(1)).unwrap();
    let loaded_texts: Vec<_> = loaded.messages().iter().map(|m| m.text()).collect();
    assert_eq!(loaded_texts, texts);
}

/// Saving a conversation again replaces the version stored before, rather
/// than adding a second one.
pub fn saving_again_replaces_the_earlier_version(mut repository: impl ConversationRepository) {
    let mut conversation = conversation(1, 10);
    repository.save(&conversation).unwrap();
    conversation.start_reply().unwrap();
    conversation.complete_reply("Hi!", at(20)).unwrap();
    conversation.rename(Title::new("Renamed").unwrap());

    repository.save(&conversation).unwrap();

    assert_eq!(repository.load(id(1)), Ok(conversation));
    assert_eq!(repository.list_summaries().unwrap().len(), 1);
}

/// The version saved last is the one kept, even when it has fewer
/// messages than the one before: nothing of the older version remains.
pub fn saving_a_version_with_fewer_messages_drops_the_others(
    mut repository: impl ConversationRepository,
) {
    let shorter = conversation(1, 10);
    let mut longer = shorter.clone();
    longer.add_user_message("And another", at(20)).unwrap();

    repository.save(&longer).unwrap();
    repository.save(&shorter).unwrap();

    assert_eq!(repository.load(id(1)), Ok(shorter));
}

/// Each conversation keeps its own messages and parts, whatever else is
/// stored.
pub fn conversations_are_kept_apart(mut repository: impl ConversationRepository) {
    let first = full_conversation(1);
    let second = conversation(2, 10);

    repository.save(&first).unwrap();
    repository.save(&second).unwrap();

    assert_eq!(repository.load(id(1)), Ok(first));
    assert_eq!(repository.load(id(2)), Ok(second));
}

/// Loading an id that was never saved is [`RepositoryError::NotFound`].
pub fn loading_an_unknown_conversation_is_not_found(mut repository: impl ConversationRepository) {
    repository.save(&conversation(1, 10)).unwrap();

    assert_eq!(repository.load(id(2)), Err(RepositoryError::NotFound));
}

/// A deleted conversation can no longer be loaded nor listed, and the
/// other conversations are untouched.
pub fn a_deleted_conversation_is_gone_and_the_others_stay(
    mut repository: impl ConversationRepository,
) {
    let kept = full_conversation(2);
    repository.save(&conversation(1, 10)).unwrap();
    repository.save(&kept).unwrap();

    repository.delete(id(1)).unwrap();

    assert_eq!(repository.load(id(1)), Err(RepositoryError::NotFound));
    assert_eq!(repository.load(id(2)), Ok(kept.clone()));
    assert_eq!(
        repository.list_summaries(),
        Ok(vec![ConversationSummary::from(&kept)])
    );
}

/// Deleting an id that is not stored is [`RepositoryError::NotFound`].
pub fn deleting_an_unknown_conversation_is_not_found(mut repository: impl ConversationRepository) {
    repository.save(&conversation(1, 10)).unwrap();

    assert_eq!(repository.delete(id(2)), Err(RepositoryError::NotFound));
    assert!(repository.load(id(1)).is_ok());
}

/// Summaries come most recently updated first, whatever the order the
/// conversations were saved in.
pub fn summaries_come_most_recently_updated_first(mut repository: impl ConversationRepository) {
    for (number, updated_at) in [(1, 20), (2, 30), (3, 10)] {
        repository.save(&conversation(number, updated_at)).unwrap();
    }

    let order: Vec<_> = repository
        .list_summaries()
        .unwrap()
        .into_iter()
        .map(|summary| summary.id)
        .collect();

    assert_eq!(order, [id(2), id(1), id(3)]);
}

/// A summary gives a conversation's id, title (none when it has none yet)
/// and last update time.
pub fn a_summary_carries_the_id_title_and_update_time(mut repository: impl ConversationRepository) {
    let titled = full_conversation(1);
    let untitled = Conversation::new(id(2), at(500));

    repository.save(&titled).unwrap();
    repository.save(&untitled).unwrap();

    assert_eq!(
        repository.list_summaries(),
        Ok(vec![
            ConversationSummary {
                id: id(1),
                title: Some(Title::new("Greetings").unwrap()),
                updated_at: at(5_000),
            },
            ConversationSummary {
                id: id(2),
                title: None,
                updated_at: at(500),
            },
        ])
    );
}
