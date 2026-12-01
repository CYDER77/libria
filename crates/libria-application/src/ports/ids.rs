use libria_domain::ConversationId;

/// The port through which the application gets identifiers for new
/// conversations. Use cases never make random ids themselves, so tests
/// can predict them.
pub trait IdGenerator {
    /// An identifier no conversation has had before.
    fn new_conversation_id(&mut self) -> ConversationId;
}
