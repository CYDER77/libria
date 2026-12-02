use uuid::Uuid;

use crate::{DomainError, Message, ModelDescriptor, Role, Timestamp, Title};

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
/// followed by the messages in the order they were written, with a title,
/// when it started and last changed, and the model that last replied.
///
/// The fields are private so that messages can only be added through the
/// methods below, which enforce the turn-taking rules and keep the title
/// and the update time in step with the messages.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Conversation {
    id: ConversationId,
    title: Option<Title>,
    created_at: Timestamp,
    updated_at: Timestamp,
    last_model_name: Option<String>,
    system_prompt: Option<Message>,
    messages: Vec<Message>,
    reply_in_progress: bool,
}

/// Everything a stored conversation is made of, part by part, for
/// adapters that store conversations: they take the parts of a
/// conversation with `ConversationParts::from` and rebuild it with
/// [`Conversation::restore`]. Each part is what the getter of the same
/// name returns; the system prompt is kept as its text.
///
/// A reply in progress is not one of the parts. A conversation is stored
/// between turns; and were one stored in the middle of a reply, that reply
/// could not go on once rebuilt, since whatever was writing it is gone.
///
/// The fields are public because it is plain data: `restore` checks the
/// rules.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConversationParts {
    /// See [`Conversation::id`].
    pub id: ConversationId,
    /// See [`Conversation::title`].
    pub title: Option<Title>,
    /// See [`Conversation::created_at`].
    pub created_at: Timestamp,
    /// See [`Conversation::updated_at`].
    pub updated_at: Timestamp,
    /// See [`Conversation::last_model_name`].
    pub last_model_name: Option<String>,
    /// The text of [`Conversation::system_prompt`].
    pub system_prompt: Option<String>,
    /// See [`Conversation::messages`].
    pub messages: Vec<Message>,
}

impl From<&Conversation> for ConversationParts {
    fn from(conversation: &Conversation) -> Self {
        Self {
            id: conversation.id,
            title: conversation.title.clone(),
            created_at: conversation.created_at,
            updated_at: conversation.updated_at,
            last_model_name: conversation.last_model_name.clone(),
            system_prompt: conversation
                .system_prompt
                .as_ref()
                .map(|prompt| prompt.text().to_owned()),
            messages: conversation.messages.clone(),
        }
    }
}

impl Conversation {
    /// Starts an empty conversation with no system prompt and no title,
    /// created at `now`.
    pub fn new(id: ConversationId, now: Timestamp) -> Self {
        Self {
            id,
            title: None,
            created_at: now,
            updated_at: now,
            last_model_name: None,
            system_prompt: None,
            messages: Vec::new(),
            reply_in_progress: false,
        }
    }

    /// Starts an empty conversation framed by a system prompt, created at
    /// `now`, or returns [`DomainError::EmptyText`] when the prompt is blank.
    pub fn with_system_prompt(
        id: ConversationId,
        prompt: impl Into<String>,
        now: Timestamp,
    ) -> Result<Self, DomainError> {
        let prompt = Message::new(Role::System, prompt)?;
        Ok(Self {
            system_prompt: Some(prompt),
            ..Self::new(id, now)
        })
    }

    /// Rebuilds a conversation from its stored parts, as it was saved,
    /// between turns: no reply is in progress. Checks the rules a
    /// conversation always keeps:
    /// [`DomainError::EmptyText`] when the system prompt is blank,
    /// [`DomainError::MisplacedSystemMessage`] when a system message is
    /// among the messages, and [`DomainError::EmptyModelName`] when the
    /// model name is blank.
    pub fn restore(parts: ConversationParts) -> Result<Self, DomainError> {
        let system_prompt = parts
            .system_prompt
            .map(|prompt| Message::new(Role::System, prompt))
            .transpose()?;
        if parts
            .messages
            .iter()
            .any(|message| message.role() == Role::System)
        {
            return Err(DomainError::MisplacedSystemMessage);
        }
        if parts
            .last_model_name
            .as_deref()
            .is_some_and(|name| name.trim().is_empty())
        {
            return Err(DomainError::EmptyModelName);
        }
        Ok(Self {
            id: parts.id,
            title: parts.title,
            created_at: parts.created_at,
            updated_at: parts.updated_at,
            last_model_name: parts.last_model_name,
            system_prompt,
            messages: parts.messages,
            reply_in_progress: false,
        })
    }

    /// The conversation's identifier.
    pub fn id(&self) -> ConversationId {
        self.id
    }

    /// The conversation's title: the one the user chose, or else one taken
    /// from the first user message. `None` until either exists, so the
    /// screen can show a translated placeholder instead.
    pub fn title(&self) -> Option<&Title> {
        self.title.as_ref()
    }

    /// When the conversation started.
    pub fn created_at(&self) -> Timestamp {
        self.created_at
    }

    /// When a message was last added or a reply last ended, or the start
    /// when neither has happened. Renaming does not change it, so the list
    /// of conversations, sorted by this time, follows the chatting only.
    pub fn updated_at(&self) -> Timestamp {
        self.updated_at
    }

    /// The display name of the model that last replied, if any did.
    pub fn last_model_name(&self) -> Option<&str> {
        self.last_model_name.as_deref()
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

    /// Gives the conversation the title the user chose, in place of any
    /// earlier one, derived or chosen.
    pub fn rename(&mut self, title: Title) {
        self.title = Some(title);
    }

    /// Remembers `model` as the one that replies in this conversation.
    pub fn record_model_used(&mut self, model: &ModelDescriptor) {
        self.last_model_name = Some(model.display_name().to_owned());
    }

    /// Appends what the user wrote at `now`. The first one also gives the
    /// conversation its title, unless the user already chose one. Returns
    /// [`DomainError::ReplyInProgress`] while the model is writing, so turns
    /// never interleave, and [`DomainError::EmptyText`] when the text is
    /// blank.
    pub fn add_user_message(
        &mut self,
        text: impl Into<String>,
        now: Timestamp,
    ) -> Result<(), DomainError> {
        self.ensure_no_reply_in_progress()?;
        let message = Message::new(Role::User, text)?;
        if self.title.is_none() {
            self.title = Title::derived_from(message.text());
        }
        self.messages.push(message);
        self.updated_at = now;
        Ok(())
    }

    /// Records that the model starts writing a reply, or returns
    /// [`DomainError::ReplyInProgress`] when it is already writing one.
    pub fn start_reply(&mut self) -> Result<(), DomainError> {
        self.ensure_no_reply_in_progress()?;
        self.reply_in_progress = true;
        Ok(())
    }

    /// Appends the model's finished reply and ends the reply at `now`.
    /// Returns [`DomainError::NoReplyInProgress`] when no reply was started,
    /// and [`DomainError::EmptyText`] when the reply is blank; the reply
    /// then stays in progress so the caller can still interrupt it.
    pub fn complete_reply(
        &mut self,
        text: impl Into<String>,
        now: Timestamp,
    ) -> Result<(), DomainError> {
        self.ensure_reply_in_progress()?;
        let message = Message::new(Role::Assistant, text)?;
        self.messages.push(message);
        self.end_reply(now);
        Ok(())
    }

    /// Ends the reply at `now` because the model was stopped before
    /// finishing, by the user or by an error. The partial text is appended
    /// as an interrupted assistant message, or nothing is appended when the
    /// model had written nothing yet. Returns
    /// [`DomainError::NoReplyInProgress`] when no reply was started.
    pub fn interrupt_reply(
        &mut self,
        partial_text: impl Into<String>,
        now: Timestamp,
    ) -> Result<(), DomainError> {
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
        self.end_reply(now);
        Ok(())
    }

    fn end_reply(&mut self, now: Timestamp) {
        self.reply_in_progress = false;
        self.updated_at = now;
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
    use crate::{ModelDescriptor, ModelFormat};

    #[test]
    fn a_conversation_id_gives_back_the_uuid_it_was_made_from() {
        let uuid = Uuid::from_u128(0x67e5_5044_10b1_426f_9247_bb68_0e5f_e0c8);

        assert_eq!(ConversationId::from_uuid(uuid).as_uuid(), uuid);
    }

    fn some_id() -> ConversationId {
        ConversationId::from_uuid(Uuid::from_u128(1))
    }

    fn at(millis: i64) -> Timestamp {
        Timestamp::from_unix_millis(millis)
    }

    /// When the conversations of these tests start.
    fn start() -> Timestamp {
        at(1_000)
    }

    /// A moment after [`start`], when something happens.
    fn later() -> Timestamp {
        at(2_000)
    }

    fn new_conversation() -> Conversation {
        Conversation::new(some_id(), start())
    }

    fn title(text: &str) -> Title {
        Title::new(text).unwrap()
    }

    #[test]
    fn a_new_conversation_is_empty_and_idle() {
        let conversation = new_conversation();

        assert_eq!(conversation.id(), some_id());
        assert_eq!(conversation.system_prompt(), None);
        assert!(conversation.messages().is_empty());
        assert!(!conversation.is_replying());
    }

    #[test]
    fn a_new_conversation_has_no_title_and_no_model_yet() {
        let conversation = new_conversation();

        assert_eq!(conversation.title(), None);
        assert_eq!(conversation.last_model_name(), None);
    }

    #[test]
    fn a_new_conversation_was_created_and_updated_when_it_started() {
        let conversation = new_conversation();

        assert_eq!(conversation.created_at(), start());
        assert_eq!(conversation.updated_at(), start());
    }

    #[test]
    fn a_system_prompt_is_kept_as_a_system_message() {
        let conversation =
            Conversation::with_system_prompt(some_id(), "Be brief.", start()).unwrap();

        let prompt = conversation.system_prompt().unwrap();
        assert_eq!(prompt.role(), Role::System);
        assert_eq!(prompt.text(), "Be brief.");
        assert!(conversation.messages().is_empty());
        assert_eq!(conversation.created_at(), start());
    }

    #[test]
    fn a_blank_system_prompt_is_rejected() {
        assert_eq!(
            Conversation::with_system_prompt(some_id(), " ", start()),
            Err(DomainError::EmptyText)
        );
    }

    #[test]
    fn a_user_message_is_appended_when_no_reply_is_in_progress() {
        let mut conversation = new_conversation();

        conversation.add_user_message("Hello", later()).unwrap();

        assert_eq!(
            conversation.messages(),
            [Message::new(Role::User, "Hello").unwrap()]
        );
    }

    #[test]
    fn a_user_message_updates_the_conversation_at_its_time() {
        let mut conversation = new_conversation();

        conversation.add_user_message("Hello", later()).unwrap();

        assert_eq!(conversation.created_at(), start());
        assert_eq!(conversation.updated_at(), later());
    }

    #[test]
    fn the_first_user_message_gives_the_conversation_its_title() {
        let mut conversation = new_conversation();

        conversation
            .add_user_message("  What is\na GGUF file?", later())
            .unwrap();

        assert_eq!(conversation.title(), Some(&title("What is a GGUF file?")));
    }

    #[test]
    fn later_user_messages_keep_the_title() {
        let mut conversation = replying_conversation();
        conversation.complete_reply("Hi!", later()).unwrap();

        conversation
            .add_user_message("Something else", later())
            .unwrap();

        assert_eq!(conversation.title(), Some(&title("Hello")));
    }

    #[test]
    fn a_title_chosen_before_the_first_message_is_kept() {
        let mut conversation = new_conversation();
        conversation.rename(title("Holidays"));

        conversation.add_user_message("Hello", later()).unwrap();

        assert_eq!(conversation.title(), Some(&title("Holidays")));
    }

    #[test]
    fn a_blank_user_message_is_rejected_and_nothing_changes() {
        let mut conversation = new_conversation();
        let before = conversation.clone();

        assert_eq!(
            conversation.add_user_message("", later()),
            Err(DomainError::EmptyText)
        );
        assert_eq!(conversation, before);
    }

    #[test]
    fn renaming_replaces_the_title_but_not_the_update_time() {
        let mut conversation = replying_conversation();
        conversation.complete_reply("Hi!", later()).unwrap();

        conversation.rename(title("Greetings"));

        assert_eq!(conversation.title(), Some(&title("Greetings")));
        assert_eq!(conversation.updated_at(), later());
    }

    #[test]
    fn the_model_used_is_remembered_by_its_display_name() {
        let mut conversation = new_conversation();
        let model =
            ModelDescriptor::new("Mistral 7B", "/models/mistral.gguf", ModelFormat::Gguf).unwrap();

        conversation.record_model_used(&model);

        assert_eq!(conversation.last_model_name(), Some("Mistral 7B"));
    }

    fn parts_of(conversation: &Conversation) -> ConversationParts {
        ConversationParts::from(conversation)
    }

    #[test]
    fn restoring_the_parts_of_a_conversation_gives_it_back() {
        let model =
            ModelDescriptor::new("Mistral 7B", "/models/mistral.gguf", ModelFormat::Gguf).unwrap();
        let mut conversation =
            Conversation::with_system_prompt(some_id(), "Be brief.", start()).unwrap();
        conversation.rename(title("Greetings"));
        conversation.record_model_used(&model);
        conversation.add_user_message("Hello", start()).unwrap();
        conversation.start_reply().unwrap();
        conversation.interrupt_reply("Hi", later()).unwrap();
        conversation.add_user_message("Hello?", later()).unwrap();

        assert_eq!(
            Conversation::restore(parts_of(&conversation)),
            Ok(conversation)
        );
    }

    #[test]
    fn a_conversation_restored_from_parts_taken_during_a_reply_is_between_turns() {
        let mut conversation = new_conversation();
        conversation.add_user_message("Hello", start()).unwrap();
        let between_turns = conversation.clone();
        conversation.start_reply().unwrap();

        let mut restored = Conversation::restore(parts_of(&conversation)).unwrap();

        assert_eq!(restored, between_turns);
        assert_eq!(restored.add_user_message("Hello?", later()), Ok(()));
    }

    #[test]
    fn restoring_the_parts_of_a_new_conversation_gives_it_back() {
        let conversation = new_conversation();

        assert_eq!(
            Conversation::restore(parts_of(&conversation)),
            Ok(conversation)
        );
    }

    #[test]
    fn a_blank_system_prompt_is_rejected_on_restore() {
        let parts = ConversationParts {
            system_prompt: Some(" ".to_owned()),
            ..parts_of(&new_conversation())
        };

        assert_eq!(Conversation::restore(parts), Err(DomainError::EmptyText));
    }

    #[test]
    fn a_system_message_among_the_messages_is_rejected_on_restore() {
        let parts = ConversationParts {
            messages: vec![Message::new(Role::System, "Be brief.").unwrap()],
            ..parts_of(&new_conversation())
        };

        assert_eq!(
            Conversation::restore(parts),
            Err(DomainError::MisplacedSystemMessage)
        );
    }

    #[test]
    fn a_blank_model_name_is_rejected_on_restore() {
        let parts = ConversationParts {
            last_model_name: Some(" ".to_owned()),
            ..parts_of(&new_conversation())
        };

        assert_eq!(
            Conversation::restore(parts),
            Err(DomainError::EmptyModelName)
        );
    }

    /// A conversation where the user asked something at [`start`] and the
    /// model is writing its reply.
    fn replying_conversation() -> Conversation {
        let mut conversation = new_conversation();
        conversation.add_user_message("Hello", start()).unwrap();
        conversation.start_reply().unwrap();
        conversation
    }

    #[test]
    fn a_reply_can_start_when_none_is_in_progress() {
        let mut conversation = new_conversation();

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
            conversation.add_user_message("Are you there?", later()),
            Err(DomainError::ReplyInProgress)
        );
        assert_eq!(conversation, before);
    }

    #[test]
    fn a_completed_reply_is_appended_and_ends_the_reply() {
        let mut conversation = replying_conversation();

        conversation.complete_reply("Hi!", later()).unwrap();

        assert_eq!(
            conversation.messages().last(),
            Some(&Message::new(Role::Assistant, "Hi!").unwrap())
        );
        assert!(!conversation.is_replying());
    }

    #[test]
    fn a_completed_reply_updates_the_conversation_at_its_time() {
        let mut conversation = replying_conversation();

        conversation.complete_reply("Hi!", later()).unwrap();

        assert_eq!(conversation.updated_at(), later());
    }

    #[test]
    fn completing_a_reply_is_rejected_when_none_is_in_progress() {
        let mut conversation = new_conversation();
        let before = conversation.clone();

        assert_eq!(
            conversation.complete_reply("Hi!", later()),
            Err(DomainError::NoReplyInProgress)
        );
        assert_eq!(conversation, before);
    }

    #[test]
    fn a_blank_completed_reply_is_rejected_and_the_reply_stays_in_progress() {
        let mut conversation = replying_conversation();
        let before = conversation.clone();

        assert_eq!(
            conversation.complete_reply("", later()),
            Err(DomainError::EmptyText)
        );
        assert_eq!(conversation, before);
    }

    #[test]
    fn an_interrupted_reply_is_appended_as_interrupted_and_ends_the_reply() {
        let mut conversation = replying_conversation();

        conversation
            .interrupt_reply("Once upon a", later())
            .unwrap();

        assert_eq!(
            conversation.messages().last(),
            Some(&Message::interrupted_reply("Once upon a").unwrap())
        );
        assert!(!conversation.is_replying());
    }

    #[test]
    fn an_interrupted_reply_updates_the_conversation_at_its_time() {
        let mut conversation = replying_conversation();

        conversation
            .interrupt_reply("Once upon a", later())
            .unwrap();

        assert_eq!(conversation.updated_at(), later());
    }

    #[test]
    fn interrupting_a_reply_is_rejected_when_none_is_in_progress() {
        let mut conversation = new_conversation();
        let before = conversation.clone();

        assert_eq!(
            conversation.interrupt_reply("Once upon a", later()),
            Err(DomainError::NoReplyInProgress)
        );
        assert_eq!(conversation, before);
    }

    #[test]
    fn interrupting_before_any_text_appends_nothing_and_ends_the_reply() {
        let mut conversation = replying_conversation();
        let messages_before = conversation.messages().to_vec();

        conversation.interrupt_reply("", later()).unwrap();

        assert_eq!(conversation.messages(), messages_before);
        assert!(!conversation.is_replying());
    }
}
