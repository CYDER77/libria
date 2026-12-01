//! LibrIA desktop app: the Tauri shell around the use cases.
//!
//! The inference engine and the conversations live on a worker thread of
//! their own ([`ChatWorker`]); the Tauri commands only pass requests to it.
//! Failures reach the frontend as [`ErrorCode`]s, which the UI translates.

mod commands;
mod error_code;
mod logging;
mod memory_repository;
mod system;
mod views;
mod worker;

pub use error_code::ErrorCode;
pub use views::{ConversationView, MessageView, RoleView};
pub use worker::ChatWorker;

use libria_llama::{LlamaEngine, LlamaSettings};

use crate::memory_repository::MemoryRepository;
use crate::system::{RandomIds, SystemClock};

/// Starts the app and blocks until its window is closed.
pub fn run() -> tauri::Result<()> {
    logging::init();
    let engine = LlamaEngine::new(LlamaSettings::default());
    // Conversations are kept in memory only, until they are stored on disk.
    let repository = MemoryRepository::default();
    let worker = ChatWorker::spawn(engine, repository, SystemClock, RandomIds)?;

    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .manage(worker)
        .invoke_handler(tauri::generate_handler![
            commands::load_model,
            commands::send_message,
            commands::stop_generation,
            commands::get_conversation,
        ])
        .run(tauri::generate_context!())
}
