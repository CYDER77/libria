use libria_domain::ConversationId;

use super::continue_reply::queue_turn;
use crate::ports::{ConversationRepository, ReplyListener};
use crate::queue::{GenerationQueue, Turn};

/// Use case: the user asks the model again for an answer it did not give,
/// without sending the message a second time. The new reply waits its turn
/// in `queue` as any other; once written, it takes the place of what the
/// model had only thought, if anything.
///
/// A refused request changes nothing, and `listener` hears why at once:
/// [`ApplicationError::ReplyPending`](crate::ApplicationError::ReplyPending)
/// when the conversation already waits for a reply, a domain error when its
/// last message has its answer, a repository error when it is unknown.
pub fn retry_reply<L: ReplyListener>(
    queue: &mut GenerationQueue<L>,
    repository: &dyn ConversationRepository,
    id: ConversationId,
    listener: L,
) {
    queue_turn(queue, repository, id, Turn::Retry, listener);
}

#[cfg(test)]
mod tests {
    use libria_domain::{Conversation, DomainError, Timestamp};
    use uuid::Uuid;

    use super::*;
    use crate::ApplicationError;
    use crate::fakes::{FakeConversationRepository, FakeReplyListener};
    use crate::ports::RepositoryError;
    use crate::queue::GenerationState;

    fn some_id() -> ConversationId {
        ConversationId::from_uuid(Uuid::from_u128(1))
    }

    /// A repository with one conversation, where the user wrote "Hello" and
    /// the model `answer`, if anything.
    fn repository_answering(answer: Option<&str>) -> FakeConversationRepository {
        let now = Timestamp::from_unix_millis(1_000);
        let mut conversation = Conversation::new(some_id(), now);
        conversation.add_user_message("Hello", now).unwrap();
        if let Some(answer) = answer {
            conversation.start_reply().unwrap();
            conversation.complete_reply(answer, now).unwrap();
        }
        let mut repository = FakeConversationRepository::default();
        repository.save(&conversation).unwrap();
        repository
    }

    fn retry(
        queue: &mut GenerationQueue<FakeReplyListener>,
        repository: &FakeConversationRepository,
    ) -> FakeReplyListener {
        let listener = FakeReplyListener::default();
        retry_reply(queue, repository, some_id(), listener.clone());
        listener
    }

    #[test]
    fn a_message_without_an_answer_is_queued_for_another_reply() {
        let mut queue = GenerationQueue::new();

        let listener = retry(&mut queue, &repository_answering(None));

        assert_eq!(listener.end(), None);
        assert_eq!(queue.state(some_id()), GenerationState::Queued);
        assert_eq!(queue.start_next().unwrap().turn, Turn::Retry);
    }

    #[test]
    fn a_message_that_has_its_answer_is_refused_and_nothing_is_queued() {
        let mut queue = GenerationQueue::new();

        let listener = retry(&mut queue, &repository_answering(Some("Hi!")));

        assert_eq!(
            listener.end(),
            Some(Err(DomainError::NoReplyToRetry.into()))
        );
        assert_eq!(queue.state(some_id()), GenerationState::Idle);
    }

    #[test]
    fn a_conversation_that_already_waits_for_a_reply_is_refused() {
        let repository = repository_answering(None);
        let mut queue = GenerationQueue::new();
        retry(&mut queue, &repository);

        let second = retry(&mut queue, &repository);

        assert_eq!(second.end(), Some(Err(ApplicationError::ReplyPending)));
    }

    #[test]
    fn an_unknown_conversation_is_not_found() {
        let mut queue = GenerationQueue::new();

        let listener = retry(&mut queue, &FakeConversationRepository::default());

        assert_eq!(
            listener.end(),
            Some(Err(ApplicationError::Repository(RepositoryError::NotFound)))
        );
    }
}
