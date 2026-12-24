use libria_domain::{Conversation, ThinkingChoice};

use crate::ApplicationError;
use crate::ports::{Clock, ConversationRepository, IdGenerator};

/// Use case: the user starts a new, empty conversation, where the model
/// thinks before it answers as `thinking` says. It gets a fresh id, is created
/// now, and is stored before being returned.
pub fn create_conversation(
    repository: &mut dyn ConversationRepository,
    clock: &dyn Clock,
    ids: &mut dyn IdGenerator,
    thinking: ThinkingChoice,
) -> Result<Conversation, ApplicationError> {
    let mut conversation = Conversation::new(ids.new_conversation_id(), clock.now());
    conversation.set_thinking(thinking);
    repository.save(&conversation)?;
    Ok(conversation)
}

#[cfg(test)]
mod tests {
    use libria_domain::{ConversationId, Timestamp};
    use uuid::Uuid;

    use super::*;
    use crate::fakes::{FakeClock, FakeConversationRepository, FakeIdGenerator};
    use crate::ports::RepositoryError;

    fn id(number: u128) -> ConversationId {
        ConversationId::from_uuid(Uuid::from_u128(number))
    }

    #[test]
    fn a_new_conversation_gets_a_fresh_id_the_current_time_and_the_choice_made_and_is_stored() {
        let mut repository = FakeConversationRepository::default();
        let clock = FakeClock::at(Timestamp::from_unix_millis(1_000));
        let mut ids = FakeIdGenerator::default();

        let chosen = ThinkingChoice {
            enabled: false,
            ..ThinkingChoice::default()
        };

        let created = create_conversation(&mut repository, &clock, &mut ids, chosen).unwrap();

        assert_eq!(created.id(), id(1));
        assert_eq!(created.created_at(), Timestamp::from_unix_millis(1_000));
        assert!(created.messages().is_empty());
        assert_eq!(created.thinking(), chosen);
        assert_eq!(repository.load(id(1)), Ok(created));
    }

    #[test]
    fn each_new_conversation_gets_its_own_id() {
        let mut repository = FakeConversationRepository::default();
        let mut ids = FakeIdGenerator::default();

        let first = create_conversation(
            &mut repository,
            &FakeClock::default(),
            &mut ids,
            ThinkingChoice::default(),
        )
        .unwrap();
        let second = create_conversation(
            &mut repository,
            &FakeClock::default(),
            &mut ids,
            ThinkingChoice::default(),
        )
        .unwrap();

        assert_ne!(first.id(), second.id());
        assert_eq!(repository.list_summaries().unwrap().len(), 2);
    }

    #[test]
    fn a_conversation_that_cannot_be_stored_is_reported() {
        let mut repository = FakeConversationRepository::default();
        let failure = RepositoryError::StorageFailure("disk full".to_owned());
        repository.fail_saves_after(0, failure.clone());

        let result = create_conversation(
            &mut repository,
            &FakeClock::default(),
            &mut FakeIdGenerator::default(),
            ThinkingChoice::default(),
        );

        assert_eq!(result, Err(ApplicationError::Repository(failure)));
    }
}
