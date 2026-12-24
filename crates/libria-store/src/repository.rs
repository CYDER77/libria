use std::path::Path;

use libria_application::ports::{ConversationRepository, ConversationSummary, RepositoryError};
use libria_domain::{
    Conversation, ConversationId, ConversationParts, Interruption, Message, ReasoningEffort,
    ReasoningLimit, Role, ThinkingChoice, Timestamp, Title,
};
use rusqlite::{Connection, OptionalExtension, Row, Transaction, params};
use uuid::Uuid;

use crate::database;
use crate::error::StoreError;

/// Keeps conversations in a SQLite database file, so they outlive the app.
///
/// It holds one connection to the file. The connection may move to
/// another thread (the desktop app's worker owns it) but is used by one
/// thread at a time. Every call is a transaction of its own: a save is
/// stored whole or not at all.
#[derive(Debug)]
pub struct SqliteConversationRepository {
    connection: Connection,
}

impl SqliteConversationRepository {
    /// Opens the database file at `path`, creating it when missing, and
    /// brings its schema up to date. The caller chooses the path (the app
    /// puts it in the user's data folder), and the folder must exist.
    ///
    /// Fails with [`RepositoryError::StorageFailure`] when the file cannot
    /// be opened, is not a SQLite database, or was written by a newer
    /// version of the app.
    pub fn open(path: &Path) -> Result<Self, RepositoryError> {
        Ok(Self::connect(path)?)
    }

    fn connect(path: &Path) -> Result<Self, StoreError> {
        Ok(Self {
            connection: database::open(path)?,
        })
    }

    fn write(&mut self, conversation: &Conversation) -> Result<(), StoreError> {
        let parts = ConversationParts::from(conversation);
        let transaction = self.connection.transaction()?;
        let id = id_text(parts.id);
        transaction.execute(
            "INSERT INTO conversations \
                 (id, title, created_at, updated_at, last_model_name, system_prompt, thinking, \
                  reasoning_effort, reasoning_limit) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9) \
             ON CONFLICT (id) DO UPDATE SET \
                 title = excluded.title, \
                 created_at = excluded.created_at, \
                 updated_at = excluded.updated_at, \
                 last_model_name = excluded.last_model_name, \
                 system_prompt = excluded.system_prompt, \
                 thinking = excluded.thinking, \
                 reasoning_effort = excluded.reasoning_effort, \
                 reasoning_limit = excluded.reasoning_limit",
            params![
                id,
                parts.title.as_ref().map(Title::as_str),
                parts.created_at.as_unix_millis(),
                parts.updated_at.as_unix_millis(),
                parts.last_model_name,
                parts.system_prompt,
                parts.thinking.enabled,
                effort_name(parts.thinking.effort),
                limit_name(parts.thinking.limit),
            ],
        )?;
        replace_messages(&transaction, &id, &parts.messages)?;
        transaction.commit()?;
        Ok(())
    }

    fn read(&self, id: ConversationId) -> Result<Option<Conversation>, StoreError> {
        // One read transaction, so that the conversation and its messages
        // are read at the same moment, even if another copy of the app
        // writes in between. `unchecked` because it only needs `&self`; no
        // other transaction can be open, since writing needs `&mut self`.
        let transaction = self.connection.unchecked_transaction()?;
        let id_text = id_text(id);
        let Some(row) = transaction
            .query_row(
                "SELECT title, created_at, updated_at, last_model_name, system_prompt, thinking, \
                        reasoning_effort, reasoning_limit \
                 FROM conversations WHERE id = ?1",
                [&id_text],
                ConversationRow::read,
            )
            .optional()?
        else {
            return Ok(None);
        };
        let messages = read_messages(&transaction, &id_text)?;
        Ok(Some(row.into_conversation(id, messages)?))
        // The transaction ends here, dropped; it wrote nothing to keep.
    }

    fn summaries(&self) -> Result<Vec<ConversationSummary>, StoreError> {
        let mut statement = self
            .connection
            .prepare("SELECT id, title, updated_at FROM conversations ORDER BY updated_at DESC")?;
        let rows = statement.query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, Option<String>>(1)?,
                row.get::<_, i64>(2)?,
            ))
        })?;
        rows.map(|row| {
            let (id, title, updated_at) = row?;
            Ok(ConversationSummary {
                id: parse_id(&id)?,
                title: title.as_deref().map(Title::new).transpose()?,
                updated_at: Timestamp::from_unix_millis(updated_at),
            })
        })
        .collect()
    }

    /// Deletes the conversation, its messages with it, and says whether
    /// there was one.
    fn remove(&mut self, id: ConversationId) -> Result<bool, StoreError> {
        let deleted = self
            .connection
            .execute("DELETE FROM conversations WHERE id = ?1", [id_text(id)])?;
        Ok(deleted > 0)
    }
}

impl ConversationRepository for SqliteConversationRepository {
    fn save(&mut self, conversation: &Conversation) -> Result<(), RepositoryError> {
        Ok(self.write(conversation)?)
    }

    fn load(&self, id: ConversationId) -> Result<Conversation, RepositoryError> {
        self.read(id)?.ok_or(RepositoryError::NotFound)
    }

    fn list_summaries(&self) -> Result<Vec<ConversationSummary>, RepositoryError> {
        Ok(self.summaries()?)
    }

    fn delete(&mut self, id: ConversationId) -> Result<(), RepositoryError> {
        if self.remove(id)? {
            Ok(())
        } else {
            Err(RepositoryError::NotFound)
        }
    }
}

/// Stores `messages` as the whole list of the conversation `id`, in place
/// of the earlier one. Rewriting them all is simpler than working out
/// which changed, and a conversation holds a few hundred at most.
fn replace_messages(
    transaction: &Transaction<'_>,
    id: &str,
    messages: &[Message],
) -> Result<(), StoreError> {
    transaction.execute("DELETE FROM messages WHERE conversation_id = ?1", [id])?;
    let mut insert = transaction.prepare(
        "INSERT INTO messages \
             (conversation_id, position, role, text, reasoning, interruption, limit_tokens) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
    )?;
    // Counted as i64, SQLite's integer type, rather than `enumerate`'s usize.
    for (position, message) in (0_i64..).zip(messages) {
        let (interruption, limit) = message.interruption().map(interruption_columns).unzip();
        insert.execute(params![
            id,
            position,
            role_name(message.role()),
            message.text(),
            message.reasoning(),
            interruption,
            limit.flatten(),
        ])?;
    }
    Ok(())
}

/// The messages of the conversation `id`, oldest first.
fn read_messages(connection: &Connection, id: &str) -> Result<Vec<Message>, StoreError> {
    let mut statement = connection.prepare(
        "SELECT role, text, reasoning, interruption, limit_tokens FROM messages \
         WHERE conversation_id = ?1 ORDER BY position",
    )?;
    let rows = statement.query_map([id], |row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, Option<String>>(2)?,
            row.get::<_, Option<String>>(3)?,
            row.get::<_, Option<u32>>(4)?,
        ))
    })?;
    rows.map(|row| {
        let (role, text, reasoning, interruption, limit) = row?;
        let interruption = interruption
            .map(|name| interruption_from_columns(name, limit))
            .transpose()?;
        let role = role_from_name(&role)?;
        Ok(Message::restore(role, text, reasoning, interruption)?)
    })
    .collect()
}

/// A row of the `conversations` table, its columns as SQLite gives them.
struct ConversationRow {
    title: Option<String>,
    created_at: i64,
    updated_at: i64,
    last_model_name: Option<String>,
    system_prompt: Option<String>,
    thinking: bool,
    reasoning_effort: String,
    reasoning_limit: String,
}

impl ConversationRow {
    /// Reads the columns in the order the `SELECT` of [`SqliteConversationRepository::read`] lists them.
    fn read(row: &Row<'_>) -> rusqlite::Result<Self> {
        Ok(Self {
            title: row.get(0)?,
            created_at: row.get(1)?,
            updated_at: row.get(2)?,
            last_model_name: row.get(3)?,
            system_prompt: row.get(4)?,
            thinking: row.get(5)?,
            reasoning_effort: row.get(6)?,
            reasoning_limit: row.get(7)?,
        })
    }

    /// Rebuilds the conversation `id` from this row and its `messages`,
    /// checking the domain's rules on the way.
    fn into_conversation(
        self,
        id: ConversationId,
        messages: Vec<Message>,
    ) -> Result<Conversation, StoreError> {
        let parts = ConversationParts {
            id,
            title: self.title.as_deref().map(Title::new).transpose()?,
            created_at: Timestamp::from_unix_millis(self.created_at),
            updated_at: Timestamp::from_unix_millis(self.updated_at),
            last_model_name: self.last_model_name,
            system_prompt: self.system_prompt,
            messages,
            thinking: ThinkingChoice {
                enabled: self.thinking,
                effort: effort_from_name(&self.reasoning_effort)?,
                limit: limit_from_name(&self.reasoning_limit)?,
            },
        };
        Ok(Conversation::restore(parts)?)
    }
}

/// How an id is stored: its UUID as hyphenated lowercase text, so the
/// file stays readable in any SQLite tool.
fn id_text(id: ConversationId) -> String {
    id.as_uuid().to_string()
}

fn parse_id(text: &str) -> Result<ConversationId, StoreError> {
    Ok(ConversationId::from_uuid(Uuid::parse_str(text)?))
}

/// How a role is stored. The system prompt is a column of its own, so the
/// schema accepts only "user" and "assistant" here.
fn role_name(role: Role) -> &'static str {
    match role {
        Role::System => "system",
        Role::User => "user",
        Role::Assistant => "assistant",
    }
}

fn role_from_name(name: &str) -> Result<Role, StoreError> {
    match name {
        "system" => Ok(Role::System),
        "user" => Ok(Role::User),
        "assistant" => Ok(Role::Assistant),
        other => Err(StoreError::UnknownRole(other.to_owned())),
    }
}

/// How the effort asked of a model that thinks is stored.
fn effort_name(effort: ReasoningEffort) -> &'static str {
    match effort {
        ReasoningEffort::Low => "low",
        ReasoningEffort::Medium => "medium",
        ReasoningEffort::High => "high",
    }
}

fn effort_from_name(name: &str) -> Result<ReasoningEffort, StoreError> {
    match name {
        "low" => Ok(ReasoningEffort::Low),
        "medium" => Ok(ReasoningEffort::Medium),
        "high" => Ok(ReasoningEffort::High),
        other => Err(StoreError::UnknownThinking(other.to_owned())),
    }
}

/// How the longest reasoning allowed is stored.
fn limit_name(limit: ReasoningLimit) -> &'static str {
    match limit {
        ReasoningLimit::Short => "short",
        ReasoningLimit::Medium => "medium",
        ReasoningLimit::Long => "long",
    }
}

fn limit_from_name(name: &str) -> Result<ReasoningLimit, StoreError> {
    match name {
        "short" => Ok(ReasoningLimit::Short),
        "medium" => Ok(ReasoningLimit::Medium),
        "long" => Ok(ReasoningLimit::Long),
        other => Err(StoreError::UnknownThinking(other.to_owned())),
    }
}

/// How an interruption is stored: its name, and the limit it met if any.
fn interruption_columns(interruption: Interruption) -> (&'static str, Option<u32>) {
    match interruption {
        Interruption::Stopped => ("stopped", None),
        Interruption::MaxTokens(tokens) => ("max_tokens", Some(tokens)),
        Interruption::FullContext(tokens) => ("full_context", Some(tokens)),
    }
}

fn interruption_from_columns(name: String, limit: Option<u32>) -> Result<Interruption, StoreError> {
    match (name.as_str(), limit) {
        ("stopped", None) => Ok(Interruption::Stopped),
        ("max_tokens", Some(tokens)) => Ok(Interruption::MaxTokens(tokens)),
        ("full_context", Some(tokens)) => Ok(Interruption::FullContext(tokens)),
        _ => Err(StoreError::UnknownInterruption(name)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_interruption_unknown_or_without_its_limit_is_refused() {
        for (name, limit) in [("tired", None), ("max_tokens", None), ("stopped", Some(1))] {
            assert!(matches!(
                interruption_from_columns(name.to_owned(), limit),
                Err(StoreError::UnknownInterruption(unknown)) if unknown == name
            ));
        }
    }

    #[test]
    fn each_role_is_read_back_from_its_stored_name() {
        for role in [Role::System, Role::User, Role::Assistant] {
            assert_eq!(role_from_name(role_name(role)).unwrap(), role);
        }
    }

    #[test]
    fn each_way_of_thinking_is_read_back_from_its_stored_name() {
        use {ReasoningEffort as Effort, ReasoningLimit as Limit};

        for effort in [Effort::Low, Effort::Medium, Effort::High] {
            assert_eq!(effort_from_name(effort_name(effort)).unwrap(), effort);
        }
        for limit in [Limit::Short, Limit::Medium, Limit::Long] {
            assert_eq!(limit_from_name(limit_name(limit)).unwrap(), limit);
        }
        assert!(effort_from_name("endless").is_err());
        assert!(limit_from_name("endless").is_err());
    }

    #[test]
    fn an_unknown_role_name_is_refused() {
        assert!(matches!(
            role_from_name("narrator"),
            Err(StoreError::UnknownRole(name)) if name == "narrator"
        ));
    }
}
