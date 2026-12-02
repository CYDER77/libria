//! The Tauri commands, the frontend's only way into the app. Each one reads
//! its arguments, hands the request to the [`ChatWorker`] and returns its
//! outcome; the logic lives in the worker, where it is tested without a
//! window. A conversation is named by its id in text form, as the views
//! send it.
//!
//! Every command that waits for the worker is `async` and does its waiting
//! on Tauri's thread pool for blocking work: a plain command would run on
//! the main thread and freeze the window meanwhile.

use std::path::PathBuf;

use tauri::State;
use tauri::async_runtime::spawn_blocking;
use tauri::ipc::Channel;

use crate::startup::StartupReport;
use crate::views::parse_id;
use crate::{
    ChatWorker, ConversationSummaryView, ConversationView, ErrorCode, LocalModelView,
    StartupProblemView,
};

/// Resolves with why the app opened without its conversations, or `null`
/// when it has them. The page asks first, and shows the problem in place
/// of the chat: no other command works then. Answered at once, so it
/// needs no thread of its own.
#[tauri::command]
pub fn startup_problem(report: State<'_, StartupReport>) -> Option<StartupProblemView> {
    report.0.clone()
}

/// Adds the GGUF model file at `path`, chosen by the user, to the library
/// where it is, and resolves with its entry.
#[tauri::command]
pub async fn import_model(
    path: PathBuf,
    worker: State<'_, ChatWorker>,
) -> Result<LocalModelView, ErrorCode> {
    let worker = worker.inner().clone();
    in_blocking_pool(move || worker.import_model(path)).await
}

/// Loads the model of the library whose file is at `path` in place of the
/// current model. Resolves once the model is loaded.
#[tauri::command]
pub async fn load_model(path: PathBuf, worker: State<'_, ChatWorker>) -> Result<(), ErrorCode> {
    let worker = worker.inner().clone();
    in_blocking_pool(move || worker.load_model(path)).await
}

/// Starts a new, empty conversation and resolves with it.
#[tauri::command]
pub async fn create_conversation(
    worker: State<'_, ChatWorker>,
) -> Result<ConversationView, ErrorCode> {
    let worker = worker.inner().clone();
    in_blocking_pool(move || worker.create_conversation()).await
}

/// Resolves with every conversation, the most recently updated first.
#[tauri::command]
pub async fn list_conversations(
    worker: State<'_, ChatWorker>,
) -> Result<Vec<ConversationSummaryView>, ErrorCode> {
    let worker = worker.inner().clone();
    in_blocking_pool(move || worker.list_conversations()).await
}

/// Resolves with the conversation `conversation_id` as it is stored, and
/// whether a reply is queued or being written for it.
#[tauri::command]
pub async fn open_conversation(
    conversation_id: String,
    worker: State<'_, ChatWorker>,
) -> Result<ConversationView, ErrorCode> {
    let id = parse_id(&conversation_id)?;
    let worker = worker.inner().clone();
    in_blocking_pool(move || worker.open_conversation(id)).await
}

/// Gives the conversation `conversation_id` the title the user chose.
#[tauri::command]
pub async fn rename_conversation(
    conversation_id: String,
    title: String,
    worker: State<'_, ChatWorker>,
) -> Result<(), ErrorCode> {
    let id = parse_id(&conversation_id)?;
    let worker = worker.inner().clone();
    in_blocking_pool(move || worker.rename_conversation(id, title)).await
}

/// Deletes the conversation `conversation_id` for good, withdrawing or
/// stopping its reply.
#[tauri::command]
pub async fn delete_conversation(
    conversation_id: String,
    worker: State<'_, ChatWorker>,
) -> Result<(), ErrorCode> {
    let id = parse_id(&conversation_id)?;
    let worker = worker.inner().clone();
    in_blocking_pool(move || worker.delete_conversation(id)).await
}

/// Sends the user's `text` in the conversation `conversation_id` and
/// streams the reply through `on_chunk`, one piece of text per message, in
/// order. The reply may wait behind other conversations first. Resolves
/// once the reply has ended, or once it was withdrawn before starting.
#[tauri::command]
pub async fn send_message(
    conversation_id: String,
    text: String,
    on_chunk: Channel<String>,
    worker: State<'_, ChatWorker>,
) -> Result<(), ErrorCode> {
    let id = parse_id(&conversation_id)?;
    let worker = worker.inner().clone();
    let forward = move |chunk: &str| {
        // Fails only when the window is gone, and then no one is left to
        // show the chunk to.
        let _ = on_chunk.send(chunk.to_owned());
    };
    in_blocking_pool(move || worker.send_message(id, text, forward)).await
}

/// Withdraws the reply that waits in the conversation `conversation_id`,
/// or asks the one being written to stop. Resolves at once.
#[tauri::command]
pub async fn stop_generation(
    conversation_id: String,
    worker: State<'_, ChatWorker>,
) -> Result<(), ErrorCode> {
    let id = parse_id(&conversation_id)?;
    let worker = worker.inner().clone();
    in_blocking_pool(move || worker.stop_generation(id)).await
}

/// Runs `call`, which waits for the worker, on Tauri's thread pool for
/// blocking work, so that it holds up neither the window nor the async
/// tasks that serve the other commands.
async fn in_blocking_pool<T: Send + 'static>(
    call: impl FnOnce() -> Result<T, ErrorCode> + Send + 'static,
) -> Result<T, ErrorCode> {
    // Joining fails only if `call` panicked, which is a bug.
    spawn_blocking(call)
        .await
        .map_err(|_| ErrorCode::Internal)?
}
