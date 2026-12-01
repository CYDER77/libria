use libria_domain::ConversationId;

use crate::ApplicationError;
use crate::ports::{Clock, ConversationRepository, ReplyListener};
use crate::queue::{GenerationQueue, GenerationState};

/// Use case: the user sends a message in a conversation, and the model's
/// reply waits its turn in `queue`.
///
/// The message is checked and saved at once, before the reply is queued:
/// it is kept even if the app stops before the model replies, and the
/// conversation shows it while the reply waits. `listener` then hears the
/// reply as it is written (see [`start_next_reply`](super::start_next_reply),
/// [`write_reply`](super::write_reply) and
/// [`finish_reply`](super::finish_reply)).
///
/// A refused message changes nothing, and `listener` hears why at once:
/// [`ApplicationError::ReplyPending`] when the conversation already waits
/// for a reply, a domain error for a blank message, a repository error when
/// the conversation is unknown or cannot be saved.
pub fn submit_message<L: ReplyListener>(
    queue: &mut GenerationQueue<L>,
    repository: &mut dyn ConversationRepository,
    clock: &dyn Clock,
    id: ConversationId,
    text: &str,
    listener: L,
) {
    match save_message(queue, repository, clock, id, text) {
        Ok(()) => queue.push(id, listener),
        Err(error) => listener.on_end(Err(error)),
    }
}

/// Appends the user's message to the stored conversation, unless the
/// conversation already waits for a reply.
fn save_message<L: ReplyListener>(
    queue: &GenerationQueue<L>,
    repository: &mut dyn ConversationRepository,
    clock: &dyn Clock,
    id: ConversationId,
    text: &str,
) -> Result<(), ApplicationError> {
    if queue.state(id) != GenerationState::Idle {
        return Err(ApplicationError::ReplyPending);
    }
    let mut conversation = repository.load(id)?;
    conversation.add_user_message(text, clock.now())?;
    repository.save(&conversation)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use libria_domain::{Conversation, DomainError, Message, Role, Timestamp};
    use uuid::Uuid;

    use super::*;
    use crate::fakes::{FakeClock, FakeConversationRepository, FakeReplyListener};
    use crate::ports::RepositoryError;

    fn some_id() -> ConversationId {
        ConversationId::from_uuid(Uuid::from_u128(1))
    }

    fn at(millis: i64) -> Timestamp {
        Timestamp::from_unix_millis(millis)
    }

    fn user(text: &str) -> Message {
        Message::new(Role::User, text).unwrap()
    }

    /// The ports a message goes through, with one stored conversation.
    struct Setup {
        queue: GenerationQueue<FakeReplyListener>,
        repository: FakeConversationRepository,
        clock: FakeClock,
    }

    impl Setup {
        /// An empty conversation stored at 1 s, and an empty queue.
        fn new() -> Self {
            Self::holding(Conversation::new(some_id(), at(1_000)))
        }

        /// `conversation` stored as it is, and an empty queue.
        fn holding(conversation: Conversation) -> Self {
            let mut repository = FakeConversationRepository::default();
            repository.save(&conversation).unwrap();
            Self {
                queue: GenerationQueue::new(),
                repository,
                clock: FakeClock::at(at(2_000)),
            }
        }

        /// Submits `text` to the stored conversation, and returns what its
        /// listener hears.
        fn submit(&mut self, text: &str) -> FakeReplyListener {
            let listener = FakeReplyListener::default();
            submit_message(
                &mut self.queue,
                &mut self.repository,
                &self.clock,
                some_id(),
                text,
                listener.clone(),
            );
            listener
        }

        fn stored(&self) -> Conversation {
            self.repository.load(some_id()).unwrap()
        }
    }

    #[test]
    fn the_message_is_stored_at_once_and_its_reply_waits_its_turn() {
        let mut setup = Setup::new();

        let listener = setup.submit("Hello");

        let stored = setup.stored();
        assert_eq!(stored.messages(), [user("Hello")]);
        assert_eq!(stored.updated_at(), at(2_000));
        assert!(!stored.is_replying());
        assert_eq!(setup.queue.state(some_id()), GenerationState::Queued);
        assert_eq!(listener.end(), None);
    }

    #[test]
    fn the_first_message_titles_the_conversation() {
        let mut setup = Setup::new();

        setup.submit("What is a GGUF file?");

        assert_eq!(
            setup.stored().title().map(|title| title.as_str()),
            Some("What is a GGUF file?")
        );
    }

    #[test]
    fn a_message_while_the_conversation_waits_for_a_reply_is_refused_and_changes_nothing() {
        let mut setup = Setup::new();
        let first = setup.submit("Hello");

        for _ in [GenerationState::Queued, GenerationState::Generating] {
            let second = setup.submit("Are you there?");

            assert_eq!(second.end(), Some(Err(ApplicationError::ReplyPending)));
            assert_eq!(setup.stored().messages(), [user("Hello")]);
            // The first request is still the conversation's only one.
            assert_eq!(first.end(), None);
            setup.queue.start_next();
        }
    }

    #[test]
    fn a_blank_message_is_refused_and_nothing_waits() {
        let mut setup = Setup::new();

        let listener = setup.submit("  ");

        assert_eq!(
            listener.end(),
            Some(Err(ApplicationError::Domain(DomainError::EmptyText)))
        );
        assert!(setup.stored().messages().is_empty());
        assert_eq!(setup.queue.state(some_id()), GenerationState::Idle);
    }

    #[test]
    fn a_message_to_an_unknown_conversation_is_not_found_and_nothing_waits() {
        let mut setup = Setup::new();
        let unknown = ConversationId::from_uuid(Uuid::from_u128(2));
        let listener = FakeReplyListener::default();

        submit_message(
            &mut setup.queue,
            &mut setup.repository,
            &setup.clock,
            unknown,
            "Hello",
            listener.clone(),
        );

        assert_eq!(
            listener.end(),
            Some(Err(ApplicationError::Repository(RepositoryError::NotFound)))
        );
        assert_eq!(setup.queue.state(unknown), GenerationState::Idle);
    }

    #[test]
    fn a_message_that_cannot_be_stored_is_refused_and_nothing_waits() {
        let mut setup = Setup::new();
        let failure = RepositoryError::StorageFailure("disk full".to_owned());
        setup.repository.fail_saves_after(0, failure.clone());

        let listener = setup.submit("Hello");

        assert_eq!(
            listener.end(),
            Some(Err(ApplicationError::Repository(failure)))
        );
        assert!(setup.stored().messages().is_empty());
        assert_eq!(setup.queue.state(some_id()), GenerationState::Idle);
    }

    #[test]
    fn a_conversation_stored_in_the_middle_of_a_reply_takes_no_message() {
        let mut conversation = Conversation::new(some_id(), at(1_000));
        conversation.add_user_message("Hello", at(1_000)).unwrap();
        conversation.start_reply().unwrap();
        let mut setup = Setup::holding(conversation.clone());

        let listener = setup.submit("Are you there?");

        assert_eq!(
            listener.end(),
            Some(Err(ApplicationError::Domain(DomainError::ReplyInProgress)))
        );
        assert_eq!(setup.stored(), conversation);
        assert_eq!(setup.queue.state(some_id()), GenerationState::Idle);
    }
}
