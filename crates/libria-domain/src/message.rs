use crate::DomainError;

/// Who wrote a message in a conversation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    /// Instructions that frame the whole conversation.
    System,
    /// The person chatting.
    User,
    /// The language model.
    Assistant,
}

/// One message of a conversation: who wrote it, what it says, and whether
/// the model was stopped before finishing it.
///
/// The fields are private so that a message can only be built through its
/// constructors, which guarantee the text is never blank and that only an
/// assistant reply can be marked as interrupted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Message {
    role: Role,
    text: String,
    interrupted: bool,
}

impl Message {
    /// Creates a message, or returns [`DomainError::EmptyText`] when the
    /// text is empty or only whitespace. A non-blank text is kept exactly
    /// as given, spaces included, because they may matter (code, poems).
    pub fn new(role: Role, text: impl Into<String>) -> Result<Self, DomainError> {
        let text = text.into();
        if text.trim().is_empty() {
            return Err(DomainError::EmptyText);
        }
        Ok(Self {
            role,
            text,
            interrupted: false,
        })
    }

    /// Creates an assistant reply that was stopped before the end, or
    /// returns [`DomainError::EmptyText`] when the partial text is blank.
    /// Crate-only: interruption is decided by [`crate::Conversation`].
    pub(crate) fn interrupted_reply(text: impl Into<String>) -> Result<Self, DomainError> {
        let message = Self::new(Role::Assistant, text)?;
        Ok(Self {
            interrupted: true,
            ..message
        })
    }

    /// Who wrote the message.
    pub fn role(&self) -> Role {
        self.role
    }

    /// What the message says.
    pub fn text(&self) -> &str {
        &self.text
    }

    /// Whether the model was stopped before finishing this reply.
    pub fn is_interrupted(&self) -> bool {
        self.interrupted
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_message_keeps_its_role_and_text() {
        let message = Message::new(Role::User, "Hello").unwrap();

        assert_eq!(message.role(), Role::User);
        assert_eq!(message.text(), "Hello");
    }

    #[test]
    fn an_empty_text_is_rejected() {
        assert_eq!(Message::new(Role::User, ""), Err(DomainError::EmptyText));
    }

    #[test]
    fn a_message_built_with_new_is_complete() {
        let message = Message::new(Role::Assistant, "Done.").unwrap();

        assert!(!message.is_interrupted());
    }

    #[test]
    fn an_interrupted_reply_is_an_assistant_message_marked_as_interrupted() {
        let message = Message::interrupted_reply("Once upon a").unwrap();

        assert_eq!(message.role(), Role::Assistant);
        assert_eq!(message.text(), "Once upon a");
        assert!(message.is_interrupted());
    }

    #[test]
    fn a_blank_interrupted_reply_is_rejected() {
        assert_eq!(Message::interrupted_reply(" "), Err(DomainError::EmptyText));
    }

    #[test]
    fn a_text_made_only_of_whitespace_is_rejected() {
        assert_eq!(
            Message::new(Role::User, " \n\t "),
            Err(DomainError::EmptyText)
        );
    }
}
