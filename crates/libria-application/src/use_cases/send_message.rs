use std::ops::ControlFlow;

use libria_domain::{
    Conversation, ConversationId, DomainError, GenerationParams, Message, Timestamp,
};

use crate::ApplicationError;
use crate::ports::{Clock, ConversationRepository, InferenceEngine, InferenceError};

/// Use case: the user sends a message in a conversation and the model
/// replies.
///
/// Appends the user's `text` and saves the conversation, then streams the
/// reply through `on_chunk`, appends the full assistant message and saves
/// again. Saving before the model starts means a crash loses at most the
/// reply in progress. `on_chunk` returns `Break` to cancel: the text
/// written so far is kept as an interrupted reply. On an engine error the
/// partial text is kept the same way and the error is returned. Either way
/// the stored conversation ends ready for the next message.
///
/// When the user's message cannot be saved, the engine is not asked. When
/// the reply fails and also cannot be saved, the reply's failure is
/// returned: it is the one the user is waiting to hear about.
pub fn send_message(
    engine: &mut dyn InferenceEngine,
    repository: &mut dyn ConversationRepository,
    clock: &dyn Clock,
    id: ConversationId,
    text: &str,
    params: GenerationParams,
    on_chunk: &mut dyn FnMut(&str) -> ControlFlow<()>,
) -> Result<(), ApplicationError> {
    let mut conversation = repository.load(id)?;
    conversation.add_user_message(text, clock.now())?;
    repository.save(&conversation)?;

    if let Some(model) = engine.loaded_model() {
        conversation.record_model_used(model);
    }
    conversation.start_reply()?;

    let mut reply = String::new();
    let mut cancelled = false;
    let outcome = engine.generate(&prompt(&conversation), params, &mut |chunk: &str| {
        reply.push_str(chunk);
        let flow = on_chunk(chunk);
        if flow.is_break() {
            cancelled = true;
        }
        flow
    });

    let ended = end_reply(&mut conversation, reply, cancelled, outcome, clock.now());
    let saved = repository.save(&conversation);
    ended?;
    saved?;
    Ok(())
}

/// Everything the model must read to write its reply: the system prompt,
/// if any, then every message so far.
fn prompt(conversation: &Conversation) -> Vec<Message> {
    let mut prompt = Vec::new();
    if let Some(system_prompt) = conversation.system_prompt() {
        prompt.push(system_prompt.clone());
    }
    prompt.extend_from_slice(conversation.messages());
    prompt
}

/// Records how the reply ended, at `now`. Whatever happened, the
/// conversation is no longer replying afterwards, so the user can always
/// send again.
fn end_reply(
    conversation: &mut Conversation,
    reply: String,
    cancelled: bool,
    outcome: Result<(), InferenceError>,
    now: Timestamp,
) -> Result<(), ApplicationError> {
    match outcome {
        Err(error) => {
            conversation.interrupt_reply(reply, now)?;
            Err(error.into())
        }
        Ok(()) if cancelled => {
            conversation.interrupt_reply(reply, now)?;
            Ok(())
        }
        Ok(()) => complete_reply(conversation, reply, now),
    }
}

/// Appends the finished reply. A blank reply cannot become a message, so
/// the reply is closed without one and reported as empty.
fn complete_reply(
    conversation: &mut Conversation,
    reply: String,
    now: Timestamp,
) -> Result<(), ApplicationError> {
    match conversation.complete_reply(reply, now) {
        Ok(()) => Ok(()),
        Err(DomainError::EmptyText) => {
            conversation.interrupt_reply("", now)?;
            Err(ApplicationError::EmptyReply)
        }
        Err(other) => Err(other.into()),
    }
}

#[cfg(test)]
mod tests {
    use std::panic::{AssertUnwindSafe, catch_unwind};

    use libria_domain::{
        ConversationId, DomainError, Message, ModelDescriptor, ModelFormat, Role, Temperature,
        Timestamp,
    };
    use uuid::Uuid;

    use super::*;
    use crate::fakes::{FakeClock, FakeConversationRepository, FakeEngine};
    use crate::ports::{InferenceError, RepositoryError};

    fn some_id() -> ConversationId {
        ConversationId::from_uuid(Uuid::from_u128(1))
    }

    fn at(millis: i64) -> Timestamp {
        Timestamp::from_unix_millis(millis)
    }

    /// When the conversations of these tests start.
    fn start() -> Timestamp {
        at(1_000)
    }

    fn user(text: &str) -> Message {
        Message::new(Role::User, text).unwrap()
    }

    fn assistant(text: &str) -> Message {
        Message::new(Role::Assistant, text).unwrap()
    }

    /// A caller that ignores the chunks and lets the reply run to its end.
    fn keep_going(_chunk: &str) -> ControlFlow<()> {
        ControlFlow::Continue(())
    }

    fn assert_ends_with_interrupted_reply(conversation: &Conversation, text: &str) {
        let reply = conversation.messages().last().expect("a last message");
        assert_eq!(reply.role(), Role::Assistant);
        assert_eq!(reply.text(), text);
        assert!(reply.is_interrupted());
    }

    /// The ports a message goes through, with one stored conversation.
    struct Setup {
        engine: FakeEngine,
        repository: FakeConversationRepository,
        clock: FakeClock,
    }

    impl Setup {
        /// An empty conversation stored at [`start`], and `engine`.
        fn new(engine: FakeEngine) -> Self {
            Self::holding(Conversation::new(some_id(), start()), engine)
        }

        /// `conversation` stored as it is, and `engine`.
        fn holding(conversation: Conversation, engine: FakeEngine) -> Self {
            let mut repository = FakeConversationRepository::default();
            repository.save(&conversation).unwrap();
            Self {
                engine,
                repository,
                clock: FakeClock::at(start()),
            }
        }

        fn send(&mut self, text: &str) -> Result<(), ApplicationError> {
            self.send_with(text, &mut keep_going)
        }

        fn send_with(
            &mut self,
            text: &str,
            on_chunk: &mut dyn FnMut(&str) -> ControlFlow<()>,
        ) -> Result<(), ApplicationError> {
            send_message(
                &mut self.engine,
                &mut self.repository,
                &self.clock,
                some_id(),
                text,
                GenerationParams::default(),
                on_chunk,
            )
        }

        /// The conversation as the repository holds it now.
        fn stored(&self) -> Conversation {
            self.repository.load(some_id()).unwrap()
        }
    }

    #[test]
    fn the_user_message_and_the_full_reply_are_stored() {
        let mut setup = Setup::new(FakeEngine::replying(&["Hi", " there", "!"]));

        let result = setup.send("Hello");

        assert_eq!(result, Ok(()));
        let stored = setup.stored();
        assert_eq!(stored.messages(), [user("Hello"), assistant("Hi there!")]);
        assert!(!stored.is_replying());
    }

    #[test]
    fn the_caller_receives_each_chunk_in_order() {
        let mut setup = Setup::new(FakeEngine::replying(&["Hi", " there", "!"]));
        let mut received = Vec::new();

        setup
            .send_with("Hello", &mut |chunk: &str| {
                received.push(chunk.to_owned());
                ControlFlow::Continue(())
            })
            .unwrap();

        assert_eq!(received, ["Hi", " there", "!"]);
    }

    #[test]
    fn the_engine_gets_the_system_prompt_the_whole_history_and_the_params() {
        let conversation =
            Conversation::with_system_prompt(some_id(), "Be brief.", start()).unwrap();
        let mut setup = Setup::holding(conversation, FakeEngine::replying(&["Hi"]));
        let params = GenerationParams {
            temperature: Temperature::new(0.2).unwrap(),
            ..Default::default()
        };

        for text in ["Hello", "Again"] {
            send_message(
                &mut setup.engine,
                &mut setup.repository,
                &setup.clock,
                some_id(),
                text,
                params,
                &mut keep_going,
            )
            .unwrap();
        }

        let second_call = &setup.engine.generate_calls()[1];
        assert_eq!(
            second_call.messages,
            [
                Message::new(Role::System, "Be brief.").unwrap(),
                user("Hello"),
                assistant("Hi"),
                user("Again"),
            ]
        );
        assert_eq!(second_call.params, params);
    }

    #[test]
    fn the_first_message_titles_the_conversation() {
        let mut setup = Setup::new(FakeEngine::replying(&["Hi"]));

        setup.send("What is a GGUF file?").unwrap();

        let stored = setup.stored();
        assert_eq!(
            stored.title().map(|title| title.as_str()),
            Some("What is a GGUF file?")
        );
    }

    #[test]
    fn the_conversation_is_updated_when_the_reply_ends() {
        let mut setup = Setup::new(FakeEngine::replying(&["Hi", "!"]));

        // The reply takes time: the clock moves on while it is written.
        send_message(
            &mut setup.engine,
            &mut setup.repository,
            &setup.clock,
            some_id(),
            "Hello",
            GenerationParams::default(),
            &mut |_: &str| {
                setup.clock.set(at(5_000));
                ControlFlow::Continue(())
            },
        )
        .unwrap();

        assert_eq!(setup.stored().updated_at(), at(5_000));
    }

    #[test]
    fn the_model_that_replied_is_remembered() {
        let mut engine = FakeEngine::replying(&["Hi"]);
        let model = ModelDescriptor::new("Tiny", "/models/tiny.gguf", ModelFormat::Gguf).unwrap();
        engine.load_model(&model).unwrap();
        let mut setup = Setup::new(engine);

        setup.send("Hello").unwrap();

        assert_eq!(setup.stored().last_model_name(), Some("Tiny"));
    }

    #[test]
    fn a_cancelled_reply_keeps_its_partial_text_marked_interrupted() {
        let mut setup = Setup::new(FakeEngine::replying(&["Once", " upon", " a time"]));
        let mut chunks_received = 0;

        let result = setup.send_with("Tell me a story", &mut |_: &str| {
            chunks_received += 1;
            if chunks_received == 2 {
                ControlFlow::Break(())
            } else {
                ControlFlow::Continue(())
            }
        });

        assert_eq!(result, Ok(()));
        assert_eq!(chunks_received, 2);
        let stored = setup.stored();
        assert_eq!(stored.messages().len(), 2);
        assert_ends_with_interrupted_reply(&stored, "Once upon");
        assert!(!stored.is_replying());
    }

    #[test]
    fn an_engine_error_keeps_the_partial_text_marked_interrupted() {
        let failure = InferenceError::EngineFailure("out of memory".to_owned());
        let mut setup = Setup::new(FakeEngine::replying(&["Once"]).then_failing(failure.clone()));

        let result = setup.send("Tell me a story");

        assert_eq!(result, Err(ApplicationError::Inference(failure)));
        let stored = setup.stored();
        assert_eq!(stored.messages().len(), 2);
        assert_ends_with_interrupted_reply(&stored, "Once");
        assert!(!stored.is_replying());
    }

    #[test]
    fn an_engine_error_before_any_text_keeps_only_the_user_message() {
        let mut setup =
            Setup::new(FakeEngine::default().then_failing(InferenceError::ContextTooLong));

        let result = setup.send("Hello");

        assert_eq!(
            result,
            Err(ApplicationError::Inference(InferenceError::ContextTooLong))
        );
        let stored = setup.stored();
        assert_eq!(stored.messages(), [user("Hello")]);
        assert!(!stored.is_replying());
    }

    #[test]
    fn a_conversation_interrupted_by_an_error_reloads_ready_for_the_next_message() {
        let failure = InferenceError::EngineFailure("out of memory".to_owned());
        let mut setup = Setup::new(FakeEngine::replying(&["Once"]).then_failing(failure));
        let _ = setup.send("Tell me a story");

        setup.engine = FakeEngine::replying(&["Sorry."]);
        let result = setup.send("Go on");

        assert_eq!(result, Ok(()));
        let stored = setup.stored();
        assert_eq!(stored.messages().len(), 4);
        assert!(stored.messages()[1].is_interrupted());
        assert_eq!(stored.messages()[3], assistant("Sorry."));
    }

    #[test]
    fn a_crash_during_the_reply_loses_only_the_reply() {
        let mut setup = Setup::new(FakeEngine::replying(&["Once", " upon"]));

        // A panic in the middle of the reply stands for the app dying there.
        let crash = catch_unwind(AssertUnwindSafe(|| {
            setup.send_with("Tell me a story", &mut |_: &str| -> ControlFlow<()> {
                panic!("the app stops here")
            })
        }));

        assert!(crash.is_err());
        let stored = setup.stored();
        assert_eq!(stored.messages(), [user("Tell me a story")]);
        assert!(!stored.is_replying());
        assert_eq!(setup.send("Tell me a story"), Ok(()));
    }

    #[test]
    fn when_the_user_message_cannot_be_stored_the_engine_is_not_asked() {
        let mut setup = Setup::new(FakeEngine::replying(&["Hi"]));
        let failure = RepositoryError::StorageFailure("disk full".to_owned());
        setup.repository.fail_saves_after(0, failure.clone());

        let result = setup.send("Hello");

        assert_eq!(result, Err(ApplicationError::Repository(failure)));
        assert!(setup.engine.generate_calls().is_empty());
        assert!(setup.stored().messages().is_empty());
    }

    #[test]
    fn when_the_reply_cannot_be_stored_the_failure_is_reported() {
        let mut setup = Setup::new(FakeEngine::replying(&["Hi"]));
        let failure = RepositoryError::StorageFailure("disk full".to_owned());
        setup.repository.fail_saves_after(1, failure.clone());

        let result = setup.send("Hello");

        assert_eq!(result, Err(ApplicationError::Repository(failure)));
        assert_eq!(setup.stored().messages(), [user("Hello")]);
    }

    #[test]
    fn when_the_reply_fails_and_cannot_be_stored_the_reply_failure_is_reported() {
        let mut setup =
            Setup::new(FakeEngine::default().then_failing(InferenceError::ContextTooLong));
        let failure = RepositoryError::StorageFailure("disk full".to_owned());
        setup.repository.fail_saves_after(1, failure);

        let result = setup.send("Hello");

        assert_eq!(
            result,
            Err(ApplicationError::Inference(InferenceError::ContextTooLong))
        );
    }

    #[test]
    fn sending_to_an_unknown_conversation_is_not_found_and_the_engine_is_not_asked() {
        let mut engine = FakeEngine::replying(&["Hi"]);
        let mut repository = FakeConversationRepository::default();

        let result = send_message(
            &mut engine,
            &mut repository,
            &FakeClock::default(),
            some_id(),
            "Hello",
            GenerationParams::default(),
            &mut keep_going,
        );

        assert_eq!(
            result,
            Err(ApplicationError::Repository(RepositoryError::NotFound))
        );
        assert!(engine.generate_calls().is_empty());
    }

    #[test]
    fn sending_while_a_reply_is_in_progress_is_rejected_and_changes_nothing() {
        let mut conversation = Conversation::new(some_id(), start());
        conversation.add_user_message("Hello", start()).unwrap();
        conversation.start_reply().unwrap();
        let mut setup = Setup::holding(conversation.clone(), FakeEngine::replying(&["Hi"]));

        let result = setup.send("Are you there?");

        assert_eq!(
            result,
            Err(ApplicationError::Domain(DomainError::ReplyInProgress))
        );
        assert_eq!(setup.stored(), conversation);
        assert!(setup.engine.generate_calls().is_empty());
    }

    #[test]
    fn a_blank_message_is_rejected_without_asking_the_engine() {
        let mut setup = Setup::new(FakeEngine::replying(&["Hi"]));

        let result = setup.send("  ");

        assert_eq!(
            result,
            Err(ApplicationError::Domain(DomainError::EmptyText))
        );
        assert!(setup.stored().messages().is_empty());
        assert!(setup.engine.generate_calls().is_empty());
    }

    #[test]
    fn a_reply_without_text_ends_the_reply_and_is_reported() {
        let mut setup = Setup::new(FakeEngine::replying(&[" ", "\n"]));

        let result = setup.send("Hello");

        assert_eq!(result, Err(ApplicationError::EmptyReply));
        let stored = setup.stored();
        assert_eq!(stored.messages(), [user("Hello")]);
        assert!(!stored.is_replying());
    }
}
