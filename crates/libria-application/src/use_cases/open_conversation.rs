use libria_domain::{Conversation, ConversationId};

use crate::ApplicationError;
use crate::ports::ConversationRepository;

/// Use case: the user opens a conversation to read it or carry on.
/// Returns it as stored, or a repository `NotFound` error.
pub fn open_conversation(
    repository: &dyn ConversationRepository,
    id: ConversationId,
) -> Result<Conversation, ApplicationError> {
    Ok(repository.load(id)?)
}

#[cfg(test)]
mod tests {
    use libria_domain::{ConversationId, Timestamp};
    use uuid::Uuid;

    use super::*;
    use crate::fakes::FakeConversationRepository;
    use crate::ports::RepositoryError;

    fn some_id() -> ConversationId {
        ConversationId::from_uuid(Uuid::from_u128(1))
    }

    #[test]
    fn opening_gives_back_the_stored_conversation() {
        let mut repository = FakeConversationRepository::default();
        let mut conversation = Conversation::new(some_id(), Timestamp::from_unix_millis(1_000));
        conversation
            .add_user_message("Hello", Timestamp::from_unix_millis(2_000))
            .unwrap();
        repository.save(&conversation).unwrap();

        assert_eq!(open_conversation(&repository, some_id()), Ok(conversation));
    }

    #[test]
    fn opening_an_unknown_conversation_is_not_found() {
        let repository = FakeConversationRepository::default();

        assert_eq!(
            open_conversation(&repository, some_id()),
            Err(ApplicationError::Repository(RepositoryError::NotFound))
        );
    }
}
