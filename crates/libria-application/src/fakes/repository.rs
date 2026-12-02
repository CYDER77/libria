use std::cmp::Reverse;

use libria_domain::{Conversation, ConversationId, ConversationParts};

use crate::ports::{ConversationRepository, ConversationSummary, RepositoryError};

/// A repository that keeps conversations in memory and can be told to
/// refuse saves, so use cases can be tested without a disk. Like a real
/// store, it keeps a conversation's parts, so a reply in progress is not
/// kept.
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
        let stored = as_stored(conversation)?;
        match self.position(conversation.id()) {
            Ok(index) => self.conversations[index] = stored,
            Err(_) => self.conversations.push(stored),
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

/// The conversation as a real store gives it back: rebuilt from its parts.
fn as_stored(conversation: &Conversation) -> Result<Conversation, RepositoryError> {
    // Cannot fail: the parts of a conversation keep its rules. Reported as
    // a real store reports a stored conversation that breaks one.
    Conversation::restore(ConversationParts::from(conversation))
        .map_err(|error| RepositoryError::StorageFailure(error.to_string()))
}

#[cfg(test)]
mod tests {
    use libria_domain::Timestamp;
    use uuid::Uuid;

    use super::*;

    // The rules every repository follows, the SQLite one included.
    mod contract {
        use super::FakeConversationRepository;

        crate::conversation_repository_contract!(FakeConversationRepository::default);
    }

    fn id(number: u128) -> ConversationId {
        ConversationId::from_uuid(Uuid::from_u128(number))
    }

    /// A conversation whose user wrote once, at `updated_at`.
    fn conversation(number: u128, updated_at: i64) -> Conversation {
        let mut conversation = Conversation::new(id(number), Timestamp::from_unix_millis(0));
        conversation
            .add_user_message(
                format!("Message {number}"),
                Timestamp::from_unix_millis(updated_at),
            )
            .unwrap();
        conversation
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
