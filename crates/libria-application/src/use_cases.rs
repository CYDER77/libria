//! What the user can do with the app, one function per use case. Each takes
//! the ports it needs as `&mut dyn` arguments (`&dyn` when it only reads),
//! so the caller decides which adapter (or fake) runs behind them.
//!
//! Use cases that work on a conversation take its id: they load it from
//! the [`ConversationRepository`](crate::ports::ConversationRepository) and
//! save it back, so the repository is the one place where conversations
//! live and no caller holds a copy that could go stale.

mod create_conversation;
mod delete_conversation;
mod list_conversations;
mod load_model;
mod open_conversation;
mod rename_conversation;
mod send_message;

pub use create_conversation::create_conversation;
pub use delete_conversation::delete_conversation;
pub use list_conversations::list_conversations;
pub use load_model::load_model;
pub use open_conversation::open_conversation;
pub use rename_conversation::rename_conversation;
pub use send_message::send_message;
