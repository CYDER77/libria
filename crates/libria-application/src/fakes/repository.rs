use std::cmp::Reverse;

use libria_domain::{Conversation, ConversationId};

use crate::ports::{ConversationRepository, ConversationSummary, RepositoryError};

/// A repository that keeps conversations in memory and can be told to
/// refuse saves, so use cases can be tested without a disk.
#[derive(Debug, Default)]
pub struct FakeConversationRepository {
    conversations: Vec<Conversation>,
    /// How many more saves succeed, and the error every later one gets.
    save_failure: Option<(usize, RepositoryError)>,
}

impl FakeConversationRepository {
    /// From now on, accepts `saves` more saves, then refuses every later
    /// one with `error` and keeps what it held.
    pub fn fail_saves_after(&mut self, saves: usize, error: RepositoryError) {
        self.save_failure = Some((saves, error));
    }

    /// Takes one save from the allowance, or the error once it is used up.
    fn check_save_allowed(&mut self) -> Result<(), RepositoryError> {
        match &mut self.save_failure {
            Some((0, error)) => Err(error.clone()),
            Some((saves_left, _)) => {
                *saves_left -= 1;
                Ok(())
            }
            None => Ok(()),
        }
    }

    fn position(&self, id: ConversationId) -> Result<usize, RepositoryError> {
        self.conversations
            .iter()
            .position(|conversation| conversation.id() == id)
            .ok_or(RepositoryError::NotFound)
    }
}

impl ConversationRepository for FakeConversationRepository {
    fn save(&mut self, conversation: &Conversation) -> Result<(), RepositoryError> {
        self.check_save_allowed()?;
        match self.position(conversation.id()) {
            Ok(index) => self.conversations[index] = conversation.clone(),
            Err(_) => self.conversations.push(conversation.clone()),
        }
        Ok(())
    }

    fn load(&self, id: ConversationId) -> Result<Conversation, RepositoryError> {
        let index = self.position(id)?;
        Ok(self.conversations[index].clone())
    }

    fn list_summaries(&self) -> Result<Vec<ConversationSummary>, RepositoryError> {
        let mut summaries: Vec<_> = self
            .conversations
            .iter()
            .map(ConversationSummary::from)
            .collect();
        // `Reverse` flips the order, so the latest update comes first.
        summaries.sort_by_key(|summary| Reverse(summary.updated_at));
        Ok(summaries)
    }

    fn delete(&mut self, id: ConversationId) -> Result<(), RepositoryError> {
        let index = self.position(id)?;
        self.conversations.remove(index);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use libria_domain::{Timestamp, Title};
    use uuid::Uuid;

    use super::*;

    fn id(number: u128) -> ConversationId {
        ConversationId::from_uuid(Uuid::from_u128(number))
    }

    fn at(millis: i64) -> Timestamp {
        Timestamp::from_unix_millis(millis)
    }

    /// A conversation whose user wrote once, at `updated_at`.
    fn conversation(number: u128, updated_at: i64) -> Conversation {
        let mut conversation = Conversation::new(id(number), at(0));
        conversation
            .add_user_message(format!("Message {number}"), at(updated_at))
            .unwrap();
        conversation
    }

    #[test]
    fn a_saved_conversation_can_be_loaded_back() {
        let mut repository = FakeConversationRepository::default();

        repository.save(&conversation(1, 10)).unwrap();

        assert_eq!(repository.load(id(1)), Ok(conversation(1, 10)));
    }

    #[test]
    fn saving_again_replaces_the_earlier_version() {
        let mut repository = FakeConversationRepository::default();
        let mut renamed = conversation(1, 10);
        renamed.rename(Title::new("Renamed").unwrap());

        repository.save(&conversation(1, 10)).unwrap();
        repository.save(&renamed).unwrap();

        assert_eq!(repository.load(id(1)), Ok(renamed));
        assert_eq!(repository.list_summaries().unwrap().len(), 1);
    }

    #[test]
    fn loading_an_unknown_id_is_not_found() {
        let repository = FakeConversationRepository::default();

        assert_eq!(repository.load(id(1)), Err(RepositoryError::NotFound));
    }

    #[test]
    fn a_deleted_conversation_is_gone() {
        let mut repository = FakeConversationRepository::default();
        repository.save(&conversation(1, 10)).unwrap();

        repository.delete(id(1)).unwrap();

        assert_eq!(repository.load(id(1)), Err(RepositoryError::NotFound));
        assert_eq!(repository.list_summaries(), Ok(vec![]));
    }

    #[test]
    fn deleting_an_unknown_id_is_not_found() {
        let mut repository = FakeConversationRepository::default();

        assert_eq!(repository.delete(id(1)), Err(RepositoryError::NotFound));
    }

    #[test]
    fn summaries_come_most_recently_updated_first() {
        let mut repository = FakeConversationRepository::default();
        for (number, updated_at) in [(1, 20), (2, 30), (3, 10)] {
            repository.save(&conversation(number, updated_at)).unwrap();
        }

        let order: Vec<_> = repository
            .list_summaries()
            .unwrap()
            .into_iter()
            .map(|summary| summary.id)
            .collect();

        assert_eq!(order, [id(2), id(1), id(3)]);
    }

    #[test]
    fn when_told_to_it_refuses_saves_after_a_number_and_keeps_what_it_held() {
        let mut repository = FakeConversationRepository::default();
        let failure = RepositoryError::StorageFailure("disk full".to_owned());
        repository.fail_saves_after(1, failure.clone());

        let first = repository.save(&conversation(1, 10));
        let second = repository.save(&conversation(2, 20));

        assert_eq!(first, Ok(()));
        assert_eq!(second, Err(failure));
        assert_eq!(repository.load(id(2)), Err(RepositoryError::NotFound));
    }
}
