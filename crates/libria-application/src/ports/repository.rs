use libria_domain::{Conversation, ConversationId, Timestamp, Title};

/// The port through which the application keeps conversations, whatever
/// stores them. Every call blocks until it is done.
///
/// Conversations are saved between turns, never while the model is
/// writing a reply. A stored conversation is always ready for the next
/// message: a reply in progress is not part of what is stored (see
/// [`ConversationParts`](libria_domain::ConversationParts)).
pub trait ConversationRepository {
    /// Stores `conversation`, in place of any earlier version with the same
    /// id. A reply in progress, if any, is not stored.
    fn save(&mut self, conversation: &Conversation) -> Result<(), RepositoryError>;

    /// The stored conversation with this id, or
    /// [`RepositoryError::NotFound`] when there is none.
    fn load(&self, id: ConversationId) -> Result<Conversation, RepositoryError>;

    /// A summary of every stored conversation, the most recently updated
    /// first (see [`Conversation::updated_at`]). The order of conversations
    /// updated at the same moment is not specified.
    fn list_summaries(&self) -> Result<Vec<ConversationSummary>, RepositoryError>;

    /// Removes the conversation with this id, or returns
    /// [`RepositoryError::NotFound`] when there is none.
    fn delete(&mut self, id: ConversationId) -> Result<(), RepositoryError>;
}

/// What the list of conversations shows about each one, without its
/// messages.
///
/// The fields are public because it is plain data: no rule links them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConversationSummary {
    /// Which conversation this is, to open it.
    pub id: ConversationId,
    /// Its title, if it has one yet.
    pub title: Option<Title>,
    /// When it was last updated; the list is sorted on it.
    pub updated_at: Timestamp,
}

impl From<&Conversation> for ConversationSummary {
    fn from(conversation: &Conversation) -> Self {
        Self {
            id: conversation.id(),
            title: conversation.title().cloned(),
            updated_at: conversation.updated_at(),
        }
    }
}

/// Why a repository could not do what was asked. Adapters translate their
/// library's errors into these variants.
///
/// The `#[error]` texts are for logs and developers only. User-visible
/// text goes through the i18n layer, keyed on the variant.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum RepositoryError {
    /// No conversation is stored with the requested id: it was never
    /// saved, or it was deleted.
    #[error("conversation not found")]
    NotFound,
    /// Any other failure of the storage. The text comes from the
    /// underlying library and is meant for logs, never shown as is.
    #[error("storage failure: {0}")]
    StorageFailure(String),
}

#[cfg(test)]
mod tests {
    use uuid::Uuid;

    use super::*;

    #[test]
    fn a_summary_carries_the_id_title_and_update_time() {
        let id = ConversationId::from_uuid(Uuid::from_u128(1));
        let mut conversation = Conversation::new(id, Timestamp::from_unix_millis(1_000));
        conversation
            .add_user_message("Hello", Timestamp::from_unix_millis(2_000))
            .unwrap();

        assert_eq!(
            ConversationSummary::from(&conversation),
            ConversationSummary {
                id,
                title: Some(Title::new("Hello").unwrap()),
                updated_at: Timestamp::from_unix_millis(2_000),
            }
        );
    }
}
