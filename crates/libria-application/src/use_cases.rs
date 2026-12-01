//! What the user can do with the app, one function per use case. Each takes
//! the ports it needs as `&mut dyn` arguments (`&dyn` when it only reads),
//! so the caller decides which adapter (or fake) runs behind them.
//!
//! Use cases that work on a conversation take its id: they load it from
//! the [`ConversationRepository`](crate::ports::ConversationRepository) and
//! save it back, so the repository is the one place where conversations
//! live and no caller holds a copy that could go stale.
//!
//! A message and its reply go through the
//! [`GenerationQueue`](crate::queue::GenerationQueue) in four steps, so that
//! the model can live on a thread of its own: [`submit_message`] saves the
//! message and queues the reply; [`start_next_reply`] takes the next reply
//! off the queue; [`write_reply`], the only step that needs the engine, has
//! it written; [`finish_reply`] saves it.

mod create_conversation;
mod delete_conversation;
#[cfg(test)]
mod generation_scenarios;
mod list_conversations;
mod load_model;
mod open_conversation;
mod rename_conversation;
mod reply;
mod submit_message;

pub use create_conversation::create_conversation;
pub use delete_conversation::delete_conversation;
pub use list_conversations::list_conversations;
pub use load_model::load_model;
pub use open_conversation::open_conversation;
pub use rename_conversation::rename_conversation;
pub use reply::{ReplyJob, WrittenReply, finish_reply, start_next_reply, write_reply};
pub use submit_message::submit_message;
