//! LibrIA desktop app: the Tauri shell around the use cases.
//!
//! The inference engine and the conversations live on a worker thread of
//! their own ([`ChatWorker`]); the Tauri commands only pass requests to it.
//! Failures reach the frontend as [`ErrorCode`]s, which the UI translates.

mod commands;
mod error_code;
mod logging;
mod startup;
mod system;
mod views;
mod worker;

pub use error_code::ErrorCode;
pub use startup::StartupError;
pub use views::{ConversationView, MessageView, RoleView};
pub use worker::ChatWorker;

use libria_llama::{LlamaEngine, LlamaSettings};
use tauri::Manager;

use crate::system::{RandomIds, SystemClock};

/// Starts the app and blocks until its window is closed. When the app
/// cannot start, the reason is written to the log, then returned.
pub fn run() -> Result<(), StartupError> {
    logging::init();
    start().inspect_err(|error| tracing::error!("LibrIA could not start: {error}"))
}

fn start() -> Result<(), StartupError> {
    let app = tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .invoke_handler(tauri::generate_handler![
            commands::load_model,
            commands::send_message,
            commands::stop_generation,
            commands::get_conversation,
        ])
        .build(tauri::generate_context!())?;
    // The worker starts between `build` and `run` rather than in Tauri's
    // `setup` hook: the window only opens once `run` starts, so no command
    // can arrive before the worker is there, and a failure is returned
    // here, whereas Tauri turns a failed `setup` into a panic.
    let conversations = startup::open_conversations(&app.path().app_data_dir()?)?;
    let engine = LlamaEngine::new(LlamaSettings::default());
    let worker = ChatWorker::spawn(engine, conversations, SystemClock, RandomIds)
        .map_err(StartupError::Worker)?;
    app.manage(worker);
    app.run(|_, _| {});
    Ok(())
}
