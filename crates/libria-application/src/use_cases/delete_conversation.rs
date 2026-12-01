use libria_domain::ConversationId;

use crate::ApplicationError;
use crate::ports::ConversationRepository;

/// Use case: the user deletes a conversation for good. Returns a
/// repository `NotFound` error when there is no such conversation.
pub fn delete_conversation(
    repository: &mut dyn ConversationRepository,
    id: ConversationId,
) -> Result<(), ApplicationError> {
    repository.delete(id)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use libria_domain::{Conversation, Timestamp};
    use uuid::Uuid;

    use super::*;
    use crate::fakes::FakeConversationRepository;
    use crate::ports::RepositoryError;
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

    #[test]
    fn a_deleted_conversation_can_no_longer_be_opened() {
        let mut repository = repository_with_a_conversation();

        delete_conversation(&mut repository, some_id()).unwrap();

        assert_eq!(
            open_conversation(&repository, some_id()),
            Err(ApplicationError::Repository(RepositoryError::NotFound))
        );
    }

    #[test]
    fn a_deleted_conversation_leaves_the_list() {
        let mut repository = repository_with_a_conversation();

        delete_conversation(&mut repository, some_id()).unwrap();

        assert_eq!(list_conversations(&repository), Ok(vec![]));
    }

    #[test]
    fn deleting_an_unknown_conversation_is_not_found() {
        let mut repository = FakeConversationRepository::default();

        assert_eq!(
            delete_conversation(&mut repository, some_id()),
            Err(ApplicationError::Repository(RepositoryError::NotFound))
        );
    }
}
