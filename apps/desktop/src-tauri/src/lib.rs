//! LibrIA desktop app: the Tauri shell around the use cases.
//!
//! The inference engine and the conversations live on the threads of the
//! [`ChatWorker`]; the Tauri commands only pass requests to it. Failures
//! reach the frontend as [`ErrorCode`]s, which the UI translates, and each
//! conversation's state changes as [`GENERATION_STATE_EVENT`] events.

mod commands;
mod error_code;
mod logging;
mod startup;
mod system;
mod views;
mod worker;

pub use error_code::ErrorCode;
pub use startup::StartupError;
pub use views::{
    ConversationSummaryView, ConversationView, GENERATION_STATE_EVENT, GenerationStateView,
    MessageView, RoleView, StateChangeView,
};
pub use worker::ChatWorker;

use libria_application::queue::StateChange;
use libria_llama::{LlamaEngine, LlamaSettings};
use tauri::{Emitter, Manager};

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
            commands::create_conversation,
            commands::list_conversations,
            commands::open_conversation,
            commands::rename_conversation,
            commands::delete_conversation,
            commands::send_message,
            commands::stop_generation,
        ])
        .build(tauri::generate_context!())?;
    // The worker starts between `build` and `run` rather than in Tauri's
    // `setup` hook: the window only opens once `run` starts, so no command
    // can arrive before the worker is there, and a failure is returned
    // here, whereas Tauri turns a failed `setup` into a panic.
    let conversations = startup::open_conversations(&app.path().app_data_dir()?)?;
    let engine = LlamaEngine::new(LlamaSettings::default());
    let window = app.handle().clone();
    let on_state = move |change: StateChange| {
        // Fails only when the window is gone, and then no one is left to
        // tell.
        let _ = window.emit(GENERATION_STATE_EVENT, StateChangeView::from(change));
    };
    let worker = ChatWorker::spawn(engine, conversations, SystemClock, RandomIds, on_state)
        .map_err(StartupError::Worker)?;
    app.manage(worker);
    app.run(|_, _| {});
    Ok(())
}
