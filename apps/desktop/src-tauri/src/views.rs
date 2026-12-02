//! What the commands and events send to the frontend: plain data, copied
//! from the domain and the application so that their types never need to
//! know about serialization. Multi-word fields cross in camelCase, as
//! JavaScript writes them.

use libria_application::ports::ConversationSummary;
use libria_application::queue::{GenerationState, StateChange};
use libria_domain::{Conversation, ConversationId, LocalModel, Message, Role};
use serde::Serialize;
use uuid::Uuid;

use crate::ErrorCode;

/// The name of the event that tells the frontend a conversation changed
/// [`GenerationState`]; its payload is a [`StateChangeView`]. Mirrored in
/// src/lib/api.ts.
pub const GENERATION_STATE_EVENT: &str = "generation-state";

/// A conversation as the frontend receives it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ConversationView {
    /// Its id, a UUID in text form, to name it in later commands.
    pub id: String,
    /// Its title, or `None` until it has one.
    pub title: Option<String>,
    /// Whether a reply is queued or being written for it.
    pub state: GenerationStateView,
    /// The user and assistant messages, oldest first.
    pub messages: Vec<MessageView>,
}

/// One line of the list of conversations.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConversationSummaryView {
    /// Its id, a UUID in text form.
    pub id: String,
    /// Its title, or `None` until it has one.
    pub title: Option<String>,
    /// When it last changed, in milliseconds since the Unix epoch.
    pub updated_at: i64,
    /// Whether a reply is queued or being written for it.
    pub state: GenerationStateView,
}

/// A model of the library as the frontend receives it: the path that names
/// it in later commands, and the name it is shown by.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LocalModelView {
    /// Where its file is; it names the model in `load_model`.
    pub path: String,
    /// The name of its file.
    pub name: String,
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

/// Where a conversation stands with the model, sent as `"idle"`,
/// `"queued"` or `"generating"`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum GenerationStateView {
    /// No reply is asked for.
    Idle,
    /// A reply waits behind other conversations.
    Queued,
    /// The model is writing the reply.
    Generating,
}

/// The payload of the [`GENERATION_STATE_EVENT`]: a conversation that
/// changed state.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StateChangeView {
    /// The conversation's id, a UUID in text form.
    pub conversation_id: String,
    /// Where it stands now.
    pub state: GenerationStateView,
}

/// Why the app opened without its conversations, for the page to say so:
/// sent as `{"problem": "data_folder" | "database", "path": "…"}`, the
/// folder or the file the user may have to look at. Mirrored in
/// src/lib/api.ts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "problem", rename_all = "snake_case")]
pub enum StartupProblemView {
    /// The folder that holds the conversations could not be made.
    DataFolder {
        /// The folder.
        path: String,
    },
    /// The conversation database could not be opened.
    Database {
        /// The database file.
        path: String,
    },
}

impl ConversationView {
    /// The view of `conversation`, which stands in `state`.
    pub fn new(conversation: &Conversation, state: GenerationState) -> Self {
        Self {
            id: id_text(conversation.id()),
            title: conversation.title().map(|title| title.as_str().to_owned()),
            state: state.into(),
            messages: conversation
                .messages()
                .iter()
                .map(MessageView::from)
                .collect(),
        }
    }
}

impl From<&LocalModel> for LocalModelView {
    fn from(model: &LocalModel) -> Self {
        Self {
            // The paths the app meets come from the window, in UTF-8, so
            // nothing is lost here.
            path: model.path().to_string_lossy().into_owned(),
            name: model.file_name(),
        }
    }
}

impl ConversationSummaryView {
    /// The view of `summary`, whose conversation stands in `state`.
    pub fn new(summary: &ConversationSummary, state: GenerationState) -> Self {
        Self {
            id: id_text(summary.id),
            title: summary
                .title
                .as_ref()
                .map(|title| title.as_str().to_owned()),
            updated_at: summary.updated_at.as_unix_millis(),
            state: state.into(),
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

impl From<GenerationState> for GenerationStateView {
    fn from(state: GenerationState) -> Self {
        match state {
            GenerationState::Idle => Self::Idle,
            GenerationState::Queued => Self::Queued,
            GenerationState::Generating => Self::Generating,
        }
    }
}

impl From<StateChange> for StateChangeView {
    fn from(change: StateChange) -> Self {
        Self {
            conversation_id: id_text(change.conversation),
            state: change.state.into(),
        }
    }
}

/// A conversation id as the frontend holds it.
pub fn id_text(id: ConversationId) -> String {
    id.as_uuid().to_string()
}

/// The conversation id the frontend sent. Text that is not a UUID names no
/// conversation, so it is refused as [`ErrorCode::ConversationNotFound`].
pub fn parse_id(text: &str) -> Result<ConversationId, ErrorCode> {
    Uuid::parse_str(text)
        .map(ConversationId::from_uuid)
        .map_err(|_| ErrorCode::ConversationNotFound)
}

#[cfg(test)]
mod tests {
    use libria_domain::{LocalModel, Timestamp, Title};

    use super::*;

    #[test]
    fn a_model_of_the_library_crosses_with_its_path_and_the_name_of_its_file() {
        let model = LocalModel::imported(
            "/home/me/models/qwen2.5-0.5b-instruct-q4_k_m.gguf",
            64,
            Timestamp::from_unix_millis(0),
        )
        .unwrap();

        let json = serde_json::to_value(LocalModelView::from(&model)).unwrap();

        assert_eq!(
            json,
            serde_json::json!({
                "path": "/home/me/models/qwen2.5-0.5b-instruct-q4_k_m.gguf",
                "name": "qwen2.5-0.5b-instruct-q4_k_m.gguf",
            })
        );
    }

    fn some_id() -> ConversationId {
        ConversationId::from_uuid(Uuid::from_u128(0x67e5_5044_10b1_426f_9247_bb68_0e5f_e0c8))
    }

    /// A conversation where the user asked twice and the second reply was
    /// stopped early.
    fn conversation_with_an_interrupted_reply() -> Conversation {
        let now = Timestamp::from_unix_millis(1_000);
        let mut conversation = Conversation::new(some_id(), now);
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
            ConversationView::new(&conversation, GenerationState::Idle).messages,
            [
                view(RoleView::User, "Hi", false),
                view(RoleView::Assistant, "Hello!", false),
                view(RoleView::User, "Tell me a story", false),
                view(RoleView::Assistant, "Once upon", true),
            ]
        );
    }

    #[test]
    fn a_view_carries_the_conversation_s_id_title_and_state() {
        let conversation = conversation_with_an_interrupted_reply();

        let view = ConversationView::new(&conversation, GenerationState::Queued);

        assert_eq!(view.id, "67e55044-10b1-426f-9247-bb680e5fe0c8");
        assert_eq!(view.title.as_deref(), Some("Hi"));
        assert_eq!(view.state, GenerationStateView::Queued);
    }

    #[test]
    fn a_view_crosses_to_the_frontend_in_the_shape_it_expects() {
        let view = ConversationView {
            id: "67e55044-10b1-426f-9247-bb680e5fe0c8".to_owned(),
            title: None,
            state: GenerationStateView::Generating,
            messages: vec![view(RoleView::Assistant, "Once upon", true)],
        };

        assert_eq!(
            serde_json::to_value(view).unwrap(),
            serde_json::json!({
                "id": "67e55044-10b1-426f-9247-bb680e5fe0c8",
                "title": null,
                "state": "generating",
                "messages": [{ "role": "assistant", "text": "Once upon", "interrupted": true }]
            })
        );
    }

    #[test]
    fn a_summary_view_carries_the_id_title_update_time_and_state() {
        let summary = ConversationSummary {
            id: some_id(),
            title: Some(Title::new("Greetings").unwrap()),
            updated_at: Timestamp::from_unix_millis(5_000),
        };

        assert_eq!(
            serde_json::to_value(ConversationSummaryView::new(
                &summary,
                GenerationState::Generating
            ))
            .unwrap(),
            serde_json::json!({
                "id": "67e55044-10b1-426f-9247-bb680e5fe0c8",
                "title": "Greetings",
                "updatedAt": 5_000,
                "state": "generating"
            })
        );
    }

    #[test]
    fn each_generation_state_crosses_as_its_lowercase_name() {
        let cases = [
            (GenerationState::Idle, "idle"),
            (GenerationState::Queued, "queued"),
            (GenerationState::Generating, "generating"),
        ];

        for (state, name) in cases {
            assert_eq!(
                serde_json::to_value(GenerationStateView::from(state)).unwrap(),
                name
            );
        }
    }

    #[test]
    fn a_startup_problem_crosses_as_its_kind_and_path() {
        let problems = [
            StartupProblemView::DataFolder {
                path: "/data/org.libria.desktop".to_owned(),
            },
            StartupProblemView::Database {
                path: "/data/org.libria.desktop/libria.db".to_owned(),
            },
        ];

        let json: Vec<_> = problems
            .into_iter()
            .map(|problem| serde_json::to_value(problem).unwrap())
            .collect();

        assert_eq!(
            json,
            [
                serde_json::json!({
                    "problem": "data_folder",
                    "path": "/data/org.libria.desktop",
                }),
                serde_json::json!({
                    "problem": "database",
                    "path": "/data/org.libria.desktop/libria.db",
                }),
            ]
        );
    }

    #[test]
    fn a_state_change_crosses_as_the_conversation_id_and_its_state() {
        let change = StateChange {
            conversation: some_id(),
            state: GenerationState::Queued,
        };

        assert_eq!(
            serde_json::to_value(StateChangeView::from(change)).unwrap(),
            serde_json::json!({
                "conversationId": "67e55044-10b1-426f-9247-bb680e5fe0c8",
                "state": "queued"
            })
        );
    }

    #[test]
    fn an_id_sent_to_the_frontend_comes_back_as_the_same_id() {
        assert_eq!(parse_id(&id_text(some_id())), Ok(some_id()));
    }

    #[test]
    fn text_that_is_not_an_id_names_no_conversation() {
        for text in ["", "42", "not-a-uuid"] {
            assert_eq!(parse_id(text), Err(ErrorCode::ConversationNotFound));
        }
    }

    #[test]
    fn the_frontend_limits_a_title_to_the_domain_s_length() {
        // Read at compile time, so this test is rebuilt when api.ts changes.
        let api = include_str!("../../src/lib/api.ts");
        let declaration = format!("TITLE_MAX_CHARS = {}", Title::MAX_CHARS);

        assert!(
            api.contains(&declaration),
            "src/lib/api.ts must declare `{declaration}`"
        );
    }

    #[test]
    fn the_frontend_listens_to_the_event_under_the_same_name() {
        // Read at compile time, so this test is rebuilt when api.ts changes.
        let api = include_str!("../../src/lib/api.ts");

        assert!(
            api.contains(&format!("'{GENERATION_STATE_EVENT}'")),
            "src/lib/api.ts must listen to '{GENERATION_STATE_EVENT}'"
        );
    }
}
