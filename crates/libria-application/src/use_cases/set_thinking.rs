use libria_domain::ConversationId;

use crate::ApplicationError;
use crate::ports::ConversationRepository;

/// Use case: the user lets the model think before its next replies in a
/// conversation, or tells it not to. A reply being written goes on as it
/// began.
pub fn set_thinking(
    repository: &mut dyn ConversationRepository,
    id: ConversationId,
    thinking: bool,
) -> Result<(), ApplicationError> {
    let mut conversation = repository.load(id)?;
    conversation.set_thinking(thinking);
    repository.save(&conversation)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use libria_domain::{Conversation, Timestamp};
    use uuid::Uuid;

    use super::*;
    use crate::fakes::FakeConversationRepository;
    use crate::ports::RepositoryError;

    fn some_id() -> ConversationId {
        ConversationId::from_uuid(Uuid::from_u128(1))
    }

    #[test]
    fn the_choice_is_stored_with_the_conversation() {
        let mut repository = FakeConversationRepository::default();
        let now = Timestamp::from_unix_millis(1_000);
        repository.save(&Conversation::new(some_id(), now)).unwrap();

        set_thinking(&mut repository, some_id(), false).unwrap();
        let turned_off = repository.load(some_id()).unwrap();
        set_thinking(&mut repository, some_id(), true).unwrap();

        assert!(!turned_off.thinking());
        assert!(repository.load(some_id()).unwrap().thinking());
    }

    #[test]
    fn an_unknown_conversation_is_not_found() {
        assert_eq!(
            set_thinking(&mut FakeConversationRepository::default(), some_id(), false),
            Err(ApplicationError::Repository(RepositoryError::NotFound))
        );
    }
}
