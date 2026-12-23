use crate::{DomainError, Interruption, Reply};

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

/// One message of a conversation: who wrote it and what it says; for a
/// reply of the model, also what it thought first and why it was cut, if it
/// did and was.
///
/// The fields are private so that a message can only be built through its
/// constructors, which guarantee that it says something and that only an
/// assistant reply has a reasoning or an interruption.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Message {
    role: Role,
    text: String,
    reasoning: Option<String>,
    interruption: Option<Interruption>,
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
            reasoning: None,
            interruption: None,
        })
    }

    /// Creates the message of an assistant's reply, cut by `interruption` or
    /// complete. A blank reasoning is none. Returns
    /// [`DomainError::EmptyText`] when the reply has no answer, unless it was
    /// cut while the model still thought: the reasoning is then all there is.
    pub fn reply(reply: Reply, interruption: Option<Interruption>) -> Result<Self, DomainError> {
        let Reply { reasoning, answer } = reply;
        let reasoning = Some(reasoning).filter(|reasoning| !reasoning.trim().is_empty());
        let cut_while_thinking = interruption.is_some() && reasoning.is_some();
        if answer.trim().is_empty() && !cut_while_thinking {
            return Err(DomainError::EmptyText);
        }
        Ok(Self {
            role: Role::Assistant,
            text: answer,
            reasoning,
            interruption,
        })
    }

    /// Rebuilds a message as it was stored, for adapters that keep
    /// conversations. Checks the same rules as the other constructors:
    /// [`DomainError::EmptyText`] when the message says nothing, and
    /// [`DomainError::InterruptedNonAssistantMessage`] or
    /// [`DomainError::ReasoningInNonAssistantMessage`] when a message other
    /// than an assistant reply has what only a reply can have.
    pub fn restore(
        role: Role,
        text: impl Into<String>,
        reasoning: Option<String>,
        interruption: Option<Interruption>,
    ) -> Result<Self, DomainError> {
        if role == Role::Assistant {
            let reply = Reply {
                reasoning: reasoning.unwrap_or_default(),
                answer: text.into(),
            };
            return Self::reply(reply, interruption);
        }
        if interruption.is_some() {
            return Err(DomainError::InterruptedNonAssistantMessage);
        }
        if reasoning.is_some() {
            return Err(DomainError::ReasoningInNonAssistantMessage);
        }
        Self::new(role, text)
    }

    /// The same message with `text` after its own, a blank line between.
    pub fn followed_by(mut self, text: &str) -> Self {
        self.text.push_str("\n\n");
        self.text.push_str(text);
        self
    }

    /// Who wrote the message.
    pub fn role(&self) -> Role {
        self.role
    }

    /// What the message says. Blank only for a reply cut while the model
    /// still thought.
    pub fn text(&self) -> &str {
        &self.text
    }

    /// What the model thought before it answered, apart from the answer;
    /// `None` when it did not, or when the user wrote the message.
    pub fn reasoning(&self) -> Option<&str> {
        self.reasoning.as_deref()
    }

    /// Why the model did not finish this reply; `None` when it did.
    pub fn interruption(&self) -> Option<Interruption> {
        self.interruption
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
    fn a_message_followed_by_another_text_says_both_a_blank_line_apart() {
        let message = Message::new(Role::User, "Hello").unwrap();

        assert_eq!(
            message.followed_by("Are you there?"),
            Message::new(Role::User, "Hello\n\nAre you there?").unwrap()
        );
    }

    #[test]
    fn an_empty_text_is_rejected() {
        assert_eq!(Message::new(Role::User, ""), Err(DomainError::EmptyText));
    }

    #[test]
    fn a_message_built_with_new_is_complete_and_has_no_reasoning() {
        let message = Message::new(Role::Assistant, "Done.").unwrap();

        assert_eq!(message.interruption(), None);
        assert_eq!(message.reasoning(), None);
    }

    fn thought(reasoning: &str, answer: &str) -> Reply {
        Reply {
            reasoning: reasoning.to_owned(),
            answer: answer.to_owned(),
        }
    }

    #[test]
    fn a_reply_is_an_assistant_message_with_its_reasoning_apart() {
        let message = Message::reply(thought("Easy.", "Paris."), None).unwrap();

        assert_eq!(message.role(), Role::Assistant);
        assert_eq!(message.reasoning(), Some("Easy."));
        assert_eq!(message.text(), "Paris.");
        assert_eq!(message.interruption(), None);
    }

    #[test]
    fn a_reply_that_is_its_answer_alone_is_a_plain_assistant_message() {
        // A blank reasoning, as a model told not to think writes, is none.
        let message = Message::reply(thought(" \n", "Paris."), None);

        assert_eq!(message, Message::new(Role::Assistant, "Paris."));
    }

    #[test]
    fn a_reply_cut_before_its_end_says_why() {
        let message = Message::reply("Once upon a".into(), Some(Interruption::MaxTokens(16)));

        let message = message.unwrap();
        assert_eq!(message.text(), "Once upon a");
        assert_eq!(message.interruption(), Some(Interruption::MaxTokens(16)));
    }

    #[test]
    fn only_a_reply_cut_while_the_model_thought_can_lack_an_answer() {
        let cut = Message::reply(thought("Hmm", ""), Some(Interruption::Stopped)).unwrap();

        assert_eq!(cut.reasoning(), Some("Hmm"));
        assert_eq!(cut.text(), "");
        assert_eq!(
            Message::reply(thought("Hmm", ""), None),
            Err(DomainError::EmptyText)
        );
        assert_eq!(
            Message::reply(thought(" ", " "), Some(Interruption::Stopped)),
            Err(DomainError::EmptyText)
        );
    }

    #[test]
    fn a_restored_message_is_as_it_was_stored() {
        let cut = Some(Interruption::FullContext(4_096));
        let hello = Message::restore(Role::User, "Hello", None, None);
        let reply = Message::restore(Role::Assistant, "Once", Some("Hmm".to_owned()), cut);

        assert_eq!(hello, Message::new(Role::User, "Hello"));
        assert_eq!(reply, Message::reply(thought("Hmm", "Once"), cut));
    }

    #[test]
    fn a_blank_restored_message_is_rejected() {
        assert_eq!(
            Message::restore(Role::Assistant, " ", None, Some(Interruption::Stopped)),
            Err(DomainError::EmptyText)
        );
        assert_eq!(
            Message::restore(Role::User, " ", None, None),
            Err(DomainError::EmptyText)
        );
    }

    #[test]
    fn only_an_assistant_reply_can_be_restored_as_interrupted_or_with_reasoning() {
        for role in [Role::System, Role::User] {
            assert_eq!(
                Message::restore(role, "Hello", None, Some(Interruption::Stopped)),
                Err(DomainError::InterruptedNonAssistantMessage)
            );
            assert_eq!(
                Message::restore(role, "Hello", Some("Hmm".to_owned()), None),
                Err(DomainError::ReasoningInNonAssistantMessage)
            );
        }
    }

    #[test]
    fn a_text_made_only_of_whitespace_is_rejected() {
        assert_eq!(
            Message::new(Role::User, " \n\t "),
            Err(DomainError::EmptyText)
        );
    }
}
