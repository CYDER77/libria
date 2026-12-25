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

mod check_remote_file;
mod continue_reply;
mod create_conversation;
mod delete_conversation;
mod discard_abandoned_downloads;
mod download;
mod find_local_model;
#[cfg(test)]
mod generation_scenarios;
mod gguf_versions;
mod import_local_file;
mod judge_repository;
mod keep_downloads;
mod list_conversations;
mod list_local_models;
mod list_model_files;
mod load_model;
mod open_conversation;
mod reconcile_library;
mod remove_local_model;
mod rename_conversation;
mod reply;
mod retry_reply;
mod search_models;
mod set_thinking;
mod submit_message;
mod suggestion;
mod token;

pub use check_remote_file::check_remote_file;
pub use continue_reply::continue_reply;
pub use create_conversation::create_conversation;
pub use delete_conversation::delete_conversation;
pub use discard_abandoned_downloads::{ABANDONED_AFTER, discard_abandoned_downloads};
pub use download::{cancel_download, finish_download, request_download, run_download};
pub use find_local_model::find_local_model;
pub use gguf_versions::gguf_versions;
pub use import_local_file::import_local_file;
pub use judge_repository::{
    EngineDescriptions, FileJudge, FoundModels, JudgedPackage, judge_found, judge_repository,
};
pub use keep_downloads::{keep_downloads, restore_downloads};
pub use list_conversations::list_conversations;
pub use list_local_models::list_local_models;
pub use list_model_files::{FileChoice, RepositoryFiles, list_model_files};
pub use load_model::load_model;
pub use open_conversation::open_conversation;
pub use reconcile_library::reconcile_library;
pub use remove_local_model::remove_local_model;
pub use rename_conversation::rename_conversation;
pub use reply::{ReplyJob, WrittenReply, finish_reply, start_next_reply, write_reply};
pub use retry_reply::retry_reply;
pub use search_models::search_models;
pub use set_thinking::set_thinking;
pub use submit_message::submit_message;
pub use suggestion::Suggestion;
pub use token::{check_token, delete_token, save_token, saved_account};
