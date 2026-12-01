use libria_domain::{ConversationId, Title};

use crate::ApplicationError;
use crate::ports::ConversationRepository;

/// Use case: the user gives a conversation a title of their own. The title
/// is checked first (not blank, not too long, see [`Title::new`]), so a
/// refused title leaves the stored one as it was.
pub fn rename_conversation(
    repository: &mut dyn ConversationRepository,
    id: ConversationId,
    title: &str,
) -> Result<(), ApplicationError> {
    let title = Title::new(title)?;
    let mut conversation = repository.load(id)?;
    conversation.rename(title);
    repository.save(&conversation)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use libria_domain::{Conversation, ConversationId, DomainError, Timestamp};
    use uuid::Uuid;

    use super::*;
    use crate::fakes::FakeConversationRepository;
    use crate::ports::RepositoryError;

    fn some_id() -> ConversationId {
        ConversationId::from_uuid(Uuid::from_u128(1))
    }

    /// A repository holding one conversation, titled "Hello" after its
    /// first message.
    fn repository_with_a_conversation() -> FakeConversationRepository {
        let mut repository = FakeConversationRepository::default();
        let mut conversation = Conversation::new(some_id(), Timestamp::from_unix_millis(1_000));
        conversation
            .add_user_message("Hello", Timestamp::from_unix_millis(2_000))
            .unwrap();
        repository.save(&conversation).unwrap();
        repository
    }

    fn stored_title(repository: &FakeConversationRepository) -> String {
        let conversation = repository.load(some_id()).unwrap();
        conversation.title().unwrap().as_str().to_owned()
    }

    #[test]
    fn the_new_title_is_tidied_and_stored() {
        let mut repository = repository_with_a_conversation();

        rename_conversation(&mut repository, some_id(), "  Trip \n to Lyon ").unwrap();

        assert_eq!(stored_title(&repository), "Trip to Lyon");
    }

    #[test]
    fn renaming_leaves_the_update_time() {
        let mut repository = repository_with_a_conversation();

        rename_conversation(&mut repository, some_id(), "Trip to Lyon").unwrap();

        let conversation = repository.load(some_id()).unwrap();
        assert_eq!(
            conversation.updated_at(),
            Timestamp::from_unix_millis(2_000)
        );
    }

    #[test]
    fn a_blank_or_too_long_title_is_rejected_and_the_old_one_kept() {
        let too_long = "a".repeat(Title::MAX_CHARS + 1);
        let cases = [
            (" ", DomainError::EmptyTitle),
            (too_long.as_str(), DomainError::TitleTooLong),
        ];

        for (title, error) in cases {
            let mut repository = repository_with_a_conversation();

            let result = rename_conversation(&mut repository, some_id(), title);

            assert_eq!(result, Err(ApplicationError::Domain(error)));
            assert_eq!(stored_title(&repository), "Hello");
        }
    }

    #[test]
    fn renaming_an_unknown_conversation_is_not_found() {
        let mut repository = FakeConversationRepository::default();

        assert_eq!(
            rename_conversation(&mut repository, some_id(), "Trip to Lyon"),
            Err(ApplicationError::Repository(RepositoryError::NotFound))
        );
    }
}
