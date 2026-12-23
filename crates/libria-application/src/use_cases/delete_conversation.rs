use libria_domain::ConversationId;

use crate::ApplicationError;
use crate::ports::{ConversationRepository, ReplyListener};
use crate::queue::GenerationQueue;

/// Use case: the user deletes a conversation for good. A reply still
/// waiting for it in `queue` is withdrawn; a reply being written for it is
/// stopped, and dropped once it ends (see
/// [`finish_reply`](super::finish_reply)). Returns a repository `NotFound`
/// error when there is no such conversation.
pub fn delete_conversation<L: ReplyListener>(
    repository: &mut dyn ConversationRepository,
    queue: &mut GenerationQueue<L>,
    id: ConversationId,
) -> Result<(), ApplicationError> {
    repository.delete(id)?;
    queue.cancel(id);
    Ok(())
}

#[cfg(test)]
mod tests {
    use libria_domain::{Conversation, Timestamp};
    use uuid::Uuid;

    use super::*;
    use crate::fakes::{FakeConversationRepository, FakeReplyListener};
    use crate::ports::RepositoryError;
    use crate::queue::{GenerationState, Turn};
    use crate::use_cases::{list_conversations, open_conversation};

    fn some_id() -> ConversationId {
        ConversationId::from_uuid(Uuid::from_u128(1))
    }

    fn repository_with_a_conversation() -> FakeConversationRepository {
        let mut repository = FakeConversationRepository::default();
        let conversation = Conversation::new(some_id(), Timestamp::from_unix_millis(1_000));
        repository.save(&conversation).unwrap();
        repository
    }

    fn delete(
        repository: &mut FakeConversationRepository,
        queue: &mut GenerationQueue<FakeReplyListener>,
    ) -> Result<(), ApplicationError> {
        delete_conversation(repository, queue, some_id())
    }

    #[test]
    fn a_deleted_conversation_can_no_longer_be_opened() {
        let mut repository = repository_with_a_conversation();

        delete(&mut repository, &mut GenerationQueue::new()).unwrap();

        assert_eq!(
            open_conversation(&repository, some_id()),
            Err(ApplicationError::Repository(RepositoryError::NotFound))
        );
    }

    #[test]
    fn a_deleted_conversation_leaves_the_list() {
        let mut repository = repository_with_a_conversation();

        delete(&mut repository, &mut GenerationQueue::new()).unwrap();

        assert_eq!(list_conversations(&repository), Ok(vec![]));
    }

    #[test]
    fn deleting_an_unknown_conversation_is_not_found() {
        let mut repository = FakeConversationRepository::default();

        assert_eq!(
            delete(&mut repository, &mut GenerationQueue::new()),
            Err(ApplicationError::Repository(RepositoryError::NotFound))
        );
    }

    #[test]
    fn deleting_a_conversation_withdraws_the_reply_it_waits_for() {
        let mut repository = repository_with_a_conversation();
        let mut queue = GenerationQueue::new();
        let listener = FakeReplyListener::default();
        queue.push(some_id(), Turn::Reply, listener.clone());

        delete(&mut repository, &mut queue).unwrap();

        assert_eq!(queue.state(some_id()), GenerationState::Idle);
        assert_eq!(listener.end(), Some(Ok(())));
    }

    #[test]
    fn deleting_a_conversation_stops_the_reply_being_written_for_it() {
        let mut repository = repository_with_a_conversation();
        let mut queue = GenerationQueue::new();
        queue.push(some_id(), Turn::Reply, FakeReplyListener::default());
        let running = queue.start_next().unwrap();

        delete(&mut repository, &mut queue).unwrap();

        assert!(running.stop.is_raised());
    }

    #[test]
    fn a_conversation_that_cannot_be_deleted_keeps_its_reply() {
        let mut repository = FakeConversationRepository::default();
        let mut queue = GenerationQueue::new();
        let listener = FakeReplyListener::default();
        queue.push(some_id(), Turn::Reply, listener.clone());

        let result = delete(&mut repository, &mut queue);

        assert!(result.is_err());
        assert_eq!(queue.state(some_id()), GenerationState::Queued);
        assert_eq!(listener.end(), None);
    }
}
