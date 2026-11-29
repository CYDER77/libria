use uuid::Uuid;

use crate::{DomainError, Message, Role};

/// Identifies a conversation, stable for its whole life.
///
/// The domain never makes ids itself: generating a random UUID reads the
/// operating system, which is I/O. The caller provides one instead.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ConversationId(Uuid);

impl ConversationId {
    /// Wraps a UUID produced outside the domain.
    pub fn from_uuid(uuid: Uuid) -> Self {
        Self(uuid)
    }

    /// The underlying UUID, for adapters that store or display it.
    pub fn as_uuid(self) -> Uuid {
        self.0
    }
}

/// A chat between the user and the model: an optional system prompt
/// followed by the messages in the order they were written.
///
/// The fields are private so that messages can only be added through the
/// methods below, which enforce the turn-taking rules.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Conversation {
    id: ConversationId,
    system_prompt: Option<Message>,
    messages: Vec<Message>,
    reply_in_progress: bool,
}

impl Conversation {
    /// Starts an empty conversation with no system prompt.
    pub fn new(id: ConversationId) -> Self {
        Self {
            id,
            system_prompt: None,
            messages: Vec::new(),
            reply_in_progress: false,
        }
    }

    /// Starts an empty conversation framed by a system prompt, or returns
    /// [`DomainError::EmptyText`] when the prompt is blank.
    pub fn with_system_prompt(
        id: ConversationId,
        prompt: impl Into<String>,
    ) -> Result<Self, DomainError> {
        let prompt = Message::new(Role::System, prompt)?;
        Ok(Self {
            system_prompt: Some(prompt),
            ..Self::new(id)
        })
    }

    /// The conversation's identifier.
    pub fn id(&self) -> ConversationId {
        self.id
    }

    /// The instructions that frame the conversation, if any.
    pub fn system_prompt(&self) -> Option<&Message> {
        self.system_prompt.as_ref()
    }

    /// The user and assistant messages, oldest first.
    pub fn messages(&self) -> &[Message] {
        &self.messages
    }

    /// Whether the model is currently writing a reply.
    pub fn is_replying(&self) -> bool {
        self.reply_in_progress
    }

    /// Appends what the user wrote. Returns [`DomainError::ReplyInProgress`]
    /// while the model is writing, so turns never interleave, and
    /// [`DomainError::EmptyText`] when the text is blank.
    pub fn add_user_message(&mut self, text: impl Into<String>) -> Result<(), DomainError> {
        self.ensure_no_reply_in_progress()?;
        let message = Message::new(Role::User, text)?;
        self.messages.push(message);
        Ok(())
    }

    /// Records that the model starts writing a reply, or returns
    /// [`DomainError::ReplyInProgress`] when it is already writing one.
    pub fn start_reply(&mut self) -> Result<(), DomainError> {
        self.ensure_no_reply_in_progress()?;
        self.reply_in_progress = true;
        Ok(())
    }

    /// Appends the model's finished reply and ends the reply. Returns
    /// [`DomainError::NoReplyInProgress`] when no reply was started, and
    /// [`DomainError::EmptyText`] when the reply is blank; the reply then
    /// stays in progress so the caller can still interrupt it.
    pub fn complete_reply(&mut self, text: impl Into<String>) -> Result<(), DomainError> {
        self.ensure_reply_in_progress()?;
        let message = Message::new(Role::Assistant, text)?;
        self.messages.push(message);
        self.reply_in_progress = false;
        Ok(())
    }

    /// Ends the reply because the model was stopped before finishing, by
    /// the user or by an error. The partial text is appended as an
    /// interrupted assistant message, or nothing is appended when the model
    /// had written nothing yet. Returns [`DomainError::NoReplyInProgress`]
    /// when no reply was started.
    pub fn interrupt_reply(&mut self, partial_text: impl Into<String>) -> Result<(), DomainError> {
        self.ensure_reply_in_progress()?;
        match Message::interrupted_reply(partial_text) {
            Ok(message) => self.messages.push(message),
            // A blank partial text carries nothing worth keeping, and a
            // blank message is not allowed, so that case only ends the reply.
            Err(DomainError::EmptyText) => {}
            // Any other refusal is a broken rule the caller must hear about;
            // the reply then stays in progress, as with `complete_reply`.
            Err(other) => return Err(other),
        }
        self.reply_in_progress = false;
        Ok(())
    }

    fn ensure_reply_in_progress(&self) -> Result<(), DomainError> {
        if self.reply_in_progress {
            Ok(())
        } else {
            Err(DomainError::NoReplyInProgress)
        }
    }

    fn ensure_no_reply_in_progress(&self) -> Result<(), DomainError> {
        if self.reply_in_progress {
            Err(DomainError::ReplyInProgress)
        } else {
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_conversation_id_gives_back_the_uuid_it_was_made_from() {
        let uuid = Uuid::from_u128(0x67e5_5044_10b1_426f_9247_bb68_0e5f_e0c8);

        assert_eq!(ConversationId::from_uuid(uuid).as_uuid(), uuid);
    }

    fn some_id() -> ConversationId {
        ConversationId::from_uuid(Uuid::from_u128(1))
    }

    #[test]
    fn a_new_conversation_is_empty_and_idle() {
        let conversation = Conversation::new(some_id());

        assert_eq!(conversation.id(), some_id());
        assert_eq!(conversation.system_prompt(), None);
        assert!(conversation.messages().is_empty());
        assert!(!conversation.is_replying());
    }

    #[test]
    fn a_system_prompt_is_kept_as_a_system_message() {
        let conversation = Conversation::with_system_prompt(some_id(), "Be brief.").unwrap();

        let prompt = conversation.system_prompt().unwrap();
        assert_eq!(prompt.role(), Role::System);
        assert_eq!(prompt.text(), "Be brief.");
        assert!(conversation.messages().is_empty());
    }

    #[test]
    fn a_blank_system_prompt_is_rejected() {
        assert_eq!(
            Conversation::with_system_prompt(some_id(), " "),
            Err(DomainError::EmptyText)
        );
    }

    #[test]
    fn a_user_message_is_appended_when_no_reply_is_in_progress() {
        let mut conversation = Conversation::new(some_id());

        conversation.add_user_message("Hello").unwrap();

        assert_eq!(
            conversation.messages(),
            [Message::new(Role::User, "Hello").unwrap()]
        );
    }

    #[test]
    fn a_blank_user_message_is_rejected_and_nothing_is_appended() {
        let mut conversation = Conversation::new(some_id());

        assert_eq!(
            conversation.add_user_message(""),
            Err(DomainError::EmptyText)
        );
        assert!(conversation.messages().is_empty());
    }

    /// A conversation where the user asked something and the model is
    /// writing its reply.
    fn replying_conversation() -> Conversation {
        let mut conversation = Conversation::new(some_id());
        conversation.add_user_message("Hello").unwrap();
        conversation.start_reply().unwrap();
        conversation
    }

    #[test]
    fn a_reply_can_start_when_none_is_in_progress() {
        let mut conversation = Conversation::new(some_id());

        assert_eq!(conversation.start_reply(), Ok(()));
        assert!(conversation.is_replying());
    }

    #[test]
    fn a_reply_cannot_start_while_another_is_in_progress() {
        let mut conversation = replying_conversation();
        let before = conversation.clone();

        assert_eq!(
            conversation.start_reply(),
            Err(DomainError::ReplyInProgress)
        );
        assert_eq!(conversation, before);
    }

    #[test]
    fn a_user_message_is_rejected_while_a_reply_is_in_progress() {
        let mut conversation = replying_conversation();
        let before = conversation.clone();

        assert_eq!(
            conversation.add_user_message("Are you there?"),
            Err(DomainError::ReplyInProgress)
        );
        assert_eq!(conversation, before);
    }

    #[test]
    fn a_completed_reply_is_appended_and_ends_the_reply() {
        let mut conversation = replying_conversation();

        conversation.complete_reply("Hi!").unwrap();

        assert_eq!(
            conversation.messages().last(),
            Some(&Message::new(Role::Assistant, "Hi!").unwrap())
        );
        assert!(!conversation.is_replying());
    }

    #[test]
    fn completing_a_reply_is_rejected_when_none_is_in_progress() {
        let mut conversation = Conversation::new(some_id());
        let before = conversation.clone();

        assert_eq!(
            conversation.complete_reply("Hi!"),
            Err(DomainError::NoReplyInProgress)
        );
        assert_eq!(conversation, before);
    }

    #[test]
    fn a_blank_completed_reply_is_rejected_and_the_reply_stays_in_progress() {
        let mut conversation = replying_conversation();
        let before = conversation.clone();

        assert_eq!(conversation.complete_reply(""), Err(DomainError::EmptyText));
        assert_eq!(conversation, before);
    }

    #[test]
    fn an_interrupted_reply_is_appended_as_interrupted_and_ends_the_reply() {
        let mut conversation = replying_conversation();

        conversation.interrupt_reply("Once upon a").unwrap();

        assert_eq!(
            conversation.messages().last(),
            Some(&Message::interrupted_reply("Once upon a").unwrap())
        );
        assert!(!conversation.is_replying());
    }

    #[test]
    fn interrupting_a_reply_is_rejected_when_none_is_in_progress() {
        let mut conversation = Conversation::new(some_id());
        let before = conversation.clone();

        assert_eq!(
            conversation.interrupt_reply("Once upon a"),
            Err(DomainError::NoReplyInProgress)
        );
        assert_eq!(conversation, before);
    }

    #[test]
    fn interrupting_before_any_text_appends_nothing_and_ends_the_reply() {
        let mut conversation = replying_conversation();
        let messages_before = conversation.messages().to_vec();

        conversation.interrupt_reply("").unwrap();

        assert_eq!(conversation.messages(), messages_before);
        assert!(!conversation.is_replying());
    }
}
