//! A stand-in for the conversation storage until conversations are kept
//! on disk: they live in memory and vanish when the app closes.

use std::cmp::Reverse;

use libria_application::ports::{ConversationRepository, ConversationSummary, RepositoryError};
use libria_domain::{Conversation, ConversationId};

/// Keeps conversations in memory, for as long as the app runs. Temporary:
/// a SQLite adapter will replace it.
#[derive(Debug, Default)]
pub struct MemoryRepository {
    conversations: Vec<Conversation>,
}

impl MemoryRepository {
    fn position(&self, id: ConversationId) -> Result<usize, RepositoryError> {
        self.conversations
            .iter()
            .position(|conversation| conversation.id() == id)
            .ok_or(RepositoryError::NotFound)
    }
}

impl ConversationRepository for MemoryRepository {
    fn save(&mut self, conversation: &Conversation) -> Result<(), RepositoryError> {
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
    use libria_domain::Timestamp;
    use uuid::Uuid;

    use super::*;

    fn id(number: u128) -> ConversationId {
        ConversationId::from_uuid(Uuid::from_u128(number))
    }

    /// A conversation whose user wrote once, at `updated_at`.
    fn conversation(number: u128, updated_at: i64) -> Conversation {
        let mut conversation = Conversation::new(id(number), Timestamp::from_unix_millis(0));
        conversation
            .add_user_message("Hello", Timestamp::from_unix_millis(updated_at))
            .unwrap();
        conversation
    }

    #[test]
    fn a_saved_conversation_can_be_loaded_back() {
        let mut repository = MemoryRepository::default();

        repository.save(&conversation(1, 10)).unwrap();

        assert_eq!(repository.load(id(1)), Ok(conversation(1, 10)));
    }

    #[test]
    fn saving_again_replaces_the_earlier_version() {
        let mut repository = MemoryRepository::default();

        repository.save(&conversation(1, 10)).unwrap();
        repository.save(&conversation(1, 20)).unwrap();

        assert_eq!(repository.load(id(1)), Ok(conversation(1, 20)));
        assert_eq!(repository.list_summaries().unwrap().len(), 1);
    }

    #[test]
    fn an_unknown_or_deleted_conversation_is_not_found() {
        let mut repository = MemoryRepository::default();
        repository.save(&conversation(1, 10)).unwrap();

        repository.delete(id(1)).unwrap();

        assert_eq!(repository.load(id(1)), Err(RepositoryError::NotFound));
        assert_eq!(repository.delete(id(1)), Err(RepositoryError::NotFound));
    }

    #[test]
    fn summaries_come_most_recently_updated_first() {
        let mut repository = MemoryRepository::default();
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
}
