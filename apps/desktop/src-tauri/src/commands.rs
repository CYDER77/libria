//! The Tauri commands, the frontend's only way into the app. Each one hands
//! the request to the [`ChatWorker`] and returns its outcome; the logic
//! lives in the worker, where it is tested without a window.
//!
//! Every command that waits for the worker is `async` and does its waiting
//! on Tauri's thread pool for blocking work: a plain command would run on
//! the main thread and freeze the window until the model answers.

use std::path::PathBuf;

use tauri::State;
use tauri::async_runtime::spawn_blocking;
use tauri::ipc::Channel;

use crate::{ChatWorker, ConversationView, ErrorCode};

/// Loads the GGUF model file at `path` in place of the current model.
/// Resolves once the model is loaded.
#[tauri::command]
pub async fn load_model(path: PathBuf, worker: State<'_, ChatWorker>) -> Result<(), ErrorCode> {
    let worker = worker.inner().clone();
    in_blocking_pool(move || worker.load_model(path)).await
}

/// Sends the user's `text` and streams the reply through `on_chunk`, one
/// piece of text per message, in order. Resolves once the reply has ended.
#[tauri::command]
pub async fn send_message(
    text: String,
    on_chunk: Channel<String>,
    worker: State<'_, ChatWorker>,
) -> Result<(), ErrorCode> {
    let worker = worker.inner().clone();
    let forward = move |chunk: &str| {
        // Fails only when the window is gone, and then no one is left to
        // show the chunk to.
        let _ = on_chunk.send(chunk.to_owned());
    };
    in_blocking_pool(move || worker.send_message(text, forward)).await
}

/// Asks the reply in progress to stop. Not `async`: it only sets a flag and
/// returns at once, so running on the main thread is harmless.
#[tauri::command]
pub fn stop_generation(worker: State<'_, ChatWorker>) {
    worker.stop_generation();
}

/// The conversation so far. Asked during a reply, it resolves once the
/// reply has ended.
#[tauri::command]
pub async fn get_conversation(
    worker: State<'_, ChatWorker>,
) -> Result<ConversationView, ErrorCode> {
    let worker = worker.inner().clone();
    in_blocking_pool(move || worker.conversation()).await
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
