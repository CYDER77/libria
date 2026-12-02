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
    LocalModelView, MessageView, RoleView, StartupProblemView, StateChangeView,
};
pub use worker::{ChatWorker, Shutdown};

use libria_application::queue::StateChange;
use std::time::Duration;

use libria_llama::{LlamaEngine, LlamaSettings};
use tauri::{App, Emitter, Manager, RunEvent};

use crate::startup::StartupReport;
use crate::system::{RandomIds, SystemClock};

/// How long the app waits, as it closes, for the reply being written to
/// stop and be recorded. Stopping takes a few milliseconds, except while
/// the model still reads a long conversation, which cannot be interrupted.
const SHUTDOWN_PATIENCE: Duration = Duration::from_secs(2);

/// Starts the app and blocks until its window is closed. When the app
/// cannot start, the reason is written to the log, then returned. When
/// only its conversations cannot be opened, the window opens all the same
/// and says why.
pub fn run() -> Result<(), StartupError> {
    logging::init();
    start().inspect_err(|error| tracing::error!("LibrIA could not start: {error}"))
}

fn start() -> Result<(), StartupError> {
    let app = tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .invoke_handler(tauri::generate_handler![
            commands::startup_problem,
            commands::import_model,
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
    let (worker, problem) = match start_worker(&app) {
        Ok(worker) => (Some(worker), None),
        Err(error) => {
            let Some(problem) = error.problem() else {
                return Err(error);
            };
            tracing::error!("LibrIA opens without its conversations: {error}");
            (None, Some(problem))
        }
    };
    app.manage(StartupReport(problem));
    if let Some(worker) = &worker {
        app.manage(worker.clone());
    }
    // `run` never returns: once the window is closed, Tauri ends the
    // process at once, without dropping what the threads own. `Exit` is
    // the last moment to record the reply in progress and close the
    // database.
    app.run(move |_, event| {
        if let (RunEvent::Exit, Some(worker)) = (&event, &worker) {
            shut_down(worker);
        }
    });
    Ok(())
}

/// Opens the conversations and the library of models, brings the library
/// up to date with the disk, and starts the worker that keeps them and
/// runs the model, its state changes sent to the window.
fn start_worker(app: &App) -> Result<ChatWorker, StartupError> {
    let data_folder = app.path().app_data_dir()?;
    let mut storage = startup::open_storage(&data_folder)?;
    startup::tidy_library(&mut storage.library, &data_folder);
    let engine = LlamaEngine::new(LlamaSettings::default());
    let window = app.handle().clone();
    let on_state = move |change: StateChange| {
        // Fails only when the window is gone, and then no one is left to
        // tell.
        let _ = window.emit(GENERATION_STATE_EVENT, StateChangeView::from(change));
    };
    ChatWorker::spawn(
        engine,
        storage.conversations,
        storage.library,
        SystemClock,
        RandomIds,
        on_state,
    )
    .map_err(StartupError::Worker)
}

/// Has the worker record the reply being written and close the
/// conversations before the process ends.
fn shut_down(worker: &ChatWorker) {
    if worker.shut_down(SHUTDOWN_PATIENCE) == Shutdown::TimedOut {
        tracing::warn!(
            "a reply was still starting when LibrIA closed: its message is kept, the reply is lost"
        );
    }
}
