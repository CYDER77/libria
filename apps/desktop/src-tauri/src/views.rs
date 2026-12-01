use libria_domain::{Conversation, Message, Role};
use serde::Serialize;

/// A conversation as the frontend receives it: plain data, copied from the
/// domain so that domain types never need to know about serialization.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ConversationView {
    /// The user and assistant messages, oldest first.
    pub messages: Vec<MessageView>,
}

/// One message as the frontend receives it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct MessageView {
    /// Who wrote it.
    pub role: RoleView,
    /// What it says.
    pub text: String,
    /// Whether the model was stopped before finishing it.
    pub interrupted: bool,
}

/// Who wrote a message, sent as `"system"`, `"user"` or `"assistant"`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum RoleView {
    /// Instructions that frame the conversation.
    System,
    /// The person chatting.
    User,
    /// The language model.
    Assistant,
}

impl From<&Conversation> for ConversationView {
    fn from(conversation: &Conversation) -> Self {
        Self {
            messages: conversation
                .messages()
                .iter()
                .map(MessageView::from)
                .collect(),
        }
    }
}

impl From<&Message> for MessageView {
    fn from(message: &Message) -> Self {
        Self {
            role: message.role().into(),
            text: message.text().to_owned(),
            interrupted: message.is_interrupted(),
        }
    }
}

impl From<Role> for RoleView {
    fn from(role: Role) -> Self {
        match role {
            Role::System => Self::System,
            Role::User => Self::User,
            Role::Assistant => Self::Assistant,
        }
    }
}

#[cfg(test)]
mod tests {
    use libria_domain::{ConversationId, Timestamp};
    use uuid::Uuid;

    use super::*;

    /// A conversation where the user asked twice and the second reply was
    /// stopped early.
    fn conversation_with_an_interrupted_reply() -> Conversation {
        let id = ConversationId::from_uuid(Uuid::from_u128(1));
        let now = Timestamp::from_unix_millis(1_000);
        let mut conversation = Conversation::new(id, now);
        conversation.add_user_message("Hi", now).unwrap();
        conversation.start_reply().unwrap();
        conversation.complete_reply("Hello!", now).unwrap();
        conversation
            .add_user_message("Tell me a story", now)
            .unwrap();
        conversation.start_reply().unwrap();
        conversation.interrupt_reply("Once upon", now).unwrap();
        conversation
    }

    fn view(role: RoleView, text: &str, interrupted: bool) -> MessageView {
        MessageView {
            role,
            text: text.to_owned(),
            interrupted,
        }
    }

    #[test]
    fn a_view_lists_each_message_with_its_role_text_and_interruption() {
        let conversation = conversation_with_an_interrupted_reply();

        assert_eq!(
            ConversationView::from(&conversation).messages,
            [
                view(RoleView::User, "Hi", false),
                view(RoleView::Assistant, "Hello!", false),
                view(RoleView::User, "Tell me a story", false),
                view(RoleView::Assistant, "Once upon", true),
            ]
        );
    }

    #[test]
    fn a_view_crosses_to_the_frontend_in_the_shape_it_expects() {
        let view = ConversationView {
            messages: vec![view(RoleView::Assistant, "Once upon", true)],
        };

        assert_eq!(
            serde_json::to_value(view).unwrap(),
            serde_json::json!({
                "messages": [{ "role": "assistant", "text": "Once upon", "interrupted": true }]
            })
        );
    }
}
