use std::ops::ControlFlow;

use libria_domain::{Conversation, DomainError, GenerationParams, Message};

use crate::ApplicationError;
use crate::ports::{InferenceEngine, InferenceError};

/// Use case: the user sends a message and the model replies.
///
/// Appends the user's `text`, streams the reply through `on_chunk`, then
/// appends the full assistant message. `on_chunk` returns `Break` to cancel:
/// the text written so far is kept as an interrupted reply. On an engine
/// error the partial text is kept the same way and the error is returned.
/// Either way the conversation ends ready for the next message.
pub fn send_message(
    engine: &mut dyn InferenceEngine,
    conversation: &mut Conversation,
    text: &str,
    params: GenerationParams,
    on_chunk: &mut dyn FnMut(&str) -> ControlFlow<()>,
) -> Result<(), ApplicationError> {
    conversation.add_user_message(text)?;
    conversation.start_reply()?;

    let mut reply = String::new();
    let mut cancelled = false;
    let outcome = engine.generate(&prompt(conversation), params, &mut |chunk: &str| {
        reply.push_str(chunk);
        let flow = on_chunk(chunk);
        if flow.is_break() {
            cancelled = true;
        }
        flow
    });

    end_reply(conversation, reply, cancelled, outcome)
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

/// Records how the reply ended. Whatever happened, the conversation is no
/// longer replying afterwards, so the user can always send again.
fn end_reply(
    conversation: &mut Conversation,
    reply: String,
    cancelled: bool,
    outcome: Result<(), InferenceError>,
) -> Result<(), ApplicationError> {
    match outcome {
        Err(error) => {
            conversation.interrupt_reply(reply)?;
            Err(error.into())
        }
        Ok(()) if cancelled => {
            conversation.interrupt_reply(reply)?;
            Ok(())
        }
        Ok(()) => complete_reply(conversation, reply),
    }
}

/// Appends the finished reply. A blank reply cannot become a message, so
/// the reply is closed without one and reported as empty.
fn complete_reply(conversation: &mut Conversation, reply: String) -> Result<(), ApplicationError> {
    match conversation.complete_reply(reply) {
        Ok(()) => Ok(()),
        Err(DomainError::EmptyText) => {
            conversation.interrupt_reply("")?;
            Err(ApplicationError::EmptyReply)
        }
        Err(other) => Err(other.into()),
    }
}

#[cfg(test)]
mod tests {
    use libria_domain::{ConversationId, DomainError, Message, Role, Temperature};
    use uuid::Uuid;

    use super::*;
    use crate::fakes::FakeEngine;
    use crate::ports::InferenceError;

    fn some_id() -> ConversationId {
        ConversationId::from_uuid(Uuid::from_u128(1))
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

    #[test]
    fn the_user_message_and_the_full_reply_are_appended() {
        let mut engine = FakeEngine::replying(&["Hi", " there", "!"]);
        let mut conversation = Conversation::new(some_id());

        let result = send_message(
            &mut engine,
            &mut conversation,
            "Hello",
            GenerationParams::default(),
            &mut keep_going,
        );

        assert_eq!(result, Ok(()));
        assert_eq!(
            conversation.messages(),
            [user("Hello"), assistant("Hi there!")]
        );
        assert!(!conversation.is_replying());
    }

    #[test]
    fn the_caller_receives_each_chunk_in_order() {
        let mut engine = FakeEngine::replying(&["Hi", " there", "!"]);
        let mut conversation = Conversation::new(some_id());
        let mut received = Vec::new();

        send_message(
            &mut engine,
            &mut conversation,
            "Hello",
            GenerationParams::default(),
            &mut |chunk: &str| {
                received.push(chunk.to_owned());
                ControlFlow::Continue(())
            },
        )
        .unwrap();

        assert_eq!(received, ["Hi", " there", "!"]);
    }

    #[test]
    fn the_engine_gets_the_system_prompt_the_whole_history_and_the_params() {
        let mut engine = FakeEngine::replying(&["Hi"]);
        let mut conversation = Conversation::with_system_prompt(some_id(), "Be brief.").unwrap();
        let params = GenerationParams {
            temperature: Temperature::new(0.2).unwrap(),
            ..Default::default()
        };

        send_message(
            &mut engine,
            &mut conversation,
            "Hello",
            params,
            &mut keep_going,
        )
        .unwrap();
        send_message(
            &mut engine,
            &mut conversation,
            "Again",
            params,
            &mut keep_going,
        )
        .unwrap();

        let second_call = &engine.generate_calls()[1];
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
    fn a_cancelled_reply_keeps_its_partial_text_marked_interrupted() {
        let mut engine = FakeEngine::replying(&["Once", " upon", " a time"]);
        let mut conversation = Conversation::new(some_id());
        let mut chunks_received = 0;

        let result = send_message(
            &mut engine,
            &mut conversation,
            "Tell me a story",
            GenerationParams::default(),
            &mut |_: &str| {
                chunks_received += 1;
                if chunks_received == 2 {
                    ControlFlow::Break(())
                } else {
                    ControlFlow::Continue(())
                }
            },
        );

        assert_eq!(result, Ok(()));
        assert_eq!(chunks_received, 2);
        assert_eq!(conversation.messages().len(), 2);
        assert_ends_with_interrupted_reply(&conversation, "Once upon");
        assert!(!conversation.is_replying());
    }

    #[test]
    fn an_engine_error_keeps_the_partial_text_marked_interrupted() {
        let failure = InferenceError::EngineFailure("out of memory".to_owned());
        let mut engine = FakeEngine::replying(&["Once"]).then_failing(failure.clone());
        let mut conversation = Conversation::new(some_id());

        let result = send_message(
            &mut engine,
            &mut conversation,
            "Tell me a story",
            GenerationParams::default(),
            &mut keep_going,
        );

        assert_eq!(result, Err(ApplicationError::Inference(failure)));
        assert_eq!(conversation.messages().len(), 2);
        assert_ends_with_interrupted_reply(&conversation, "Once");
        assert!(!conversation.is_replying());
    }

    #[test]
    fn an_engine_error_before_any_text_keeps_only_the_user_message() {
        let mut engine = FakeEngine::default().then_failing(InferenceError::ContextTooLong);
        let mut conversation = Conversation::new(some_id());

        let result = send_message(
            &mut engine,
            &mut conversation,
            "Hello",
            GenerationParams::default(),
            &mut keep_going,
        );

        assert_eq!(
            result,
            Err(ApplicationError::Inference(InferenceError::ContextTooLong))
        );
        assert_eq!(conversation.messages(), [user("Hello")]);
        assert!(!conversation.is_replying());
    }

    #[test]
    fn sending_while_a_reply_is_in_progress_is_rejected_and_changes_nothing() {
        let mut engine = FakeEngine::replying(&["Hi"]);
        let mut conversation = Conversation::new(some_id());
        conversation.add_user_message("Hello").unwrap();
        conversation.start_reply().unwrap();
        let before = conversation.clone();

        let result = send_message(
            &mut engine,
            &mut conversation,
            "Are you there?",
            GenerationParams::default(),
            &mut keep_going,
        );

        assert_eq!(
            result,
            Err(ApplicationError::Domain(DomainError::ReplyInProgress))
        );
        assert_eq!(conversation, before);
        assert!(engine.generate_calls().is_empty());
    }

    #[test]
    fn a_blank_message_is_rejected_without_asking_the_engine() {
        let mut engine = FakeEngine::replying(&["Hi"]);
        let mut conversation = Conversation::new(some_id());

        let result = send_message(
            &mut engine,
            &mut conversation,
            "  ",
            GenerationParams::default(),
            &mut keep_going,
        );

        assert_eq!(
            result,
            Err(ApplicationError::Domain(DomainError::EmptyText))
        );
        assert!(conversation.messages().is_empty());
        assert!(engine.generate_calls().is_empty());
    }

    #[test]
    fn a_reply_without_text_ends_the_reply_and_is_reported() {
        let mut engine = FakeEngine::replying(&[" ", "\n"]);
        let mut conversation = Conversation::new(some_id());

        let result = send_message(
            &mut engine,
            &mut conversation,
            "Hello",
            GenerationParams::default(),
            &mut keep_going,
        );

        assert_eq!(result, Err(ApplicationError::EmptyReply));
        assert_eq!(conversation.messages(), [user("Hello")]);
        assert!(!conversation.is_replying());
    }
}
