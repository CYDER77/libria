//! LibrIA desktop app: the Tauri shell around the use cases.
//!
//! The inference engine and the conversations live on the threads of the
//! [`ChatWorker`]; the Tauri commands only pass requests to it. Failures
//! reach the frontend as [`ErrorCode`]s, which the UI translates, and each
//! conversation's state changes as [`GENERATION_STATE_EVENT`] events, what
//! it takes of the model's context window as [`CONTEXT_USE_EVENT`] ones.

mod account;
mod catalogue;
mod commands;
mod error_code;
mod logging;
mod pacing;
mod startup;
mod system;
mod views;
mod worker;

pub use account::{Account, AccountView, TokenPagesView};
pub use catalogue::{Catalogue, Engines};
pub use error_code::ErrorCode;
pub use startup::StartupError;
pub use system::{engines, server_program, startup_environment};
pub use views::{
    CONTEXT_USE_EVENT, CheckedFileView, ChecksumView, ChunkView, ContextUseView,
    ConversationSummaryView, ConversationView, DOWNLOADS_EVENT, DownloadRequestView,
    DownloadStateView, DownloadView, FailureView, FileChoiceView, FormatView,
    GENERATION_STATE_EVENT, GenerationStateView, InterruptionView, LIBRARY_EVENT, LoadFailureView,
    LoadedModelView, LocalModelView, MemoryFitView, MessageView, ModelFailureView, ModelOriginView,
    ModelSettingsView, OfferView, PackageFileView, QualityView, ReasonView, ReasoningEffortView,
    ReasoningLimitChoiceView, ReasoningLimitView, RemoteModelView, ReplyPartView,
    RepositoryFilesView, RoleView, SamplingSettingView, SamplingValueView, SearchPageView,
    SetAsideView, SettingSourceView, StartupProblemView, StateChangeView, SuggestionView,
    ThinkingChoiceView, ThinkingControlsView, VerdictView, WarningView,
};
pub use worker::{ChatWorker, Shutdown, WorkerEvents, WorkerPorts};

use std::sync::Arc;
use std::time::Duration;

use libria_application::account::TokenKeeper;
use libria_application::queue::StateChange;
use libria_candle::CandleDescription;
use libria_hub::{HubAccounts, HubCatalog, HubClient, HubDownloader, HubOptions};
use libria_keychain::KeychainStore;
use libria_llama_server::LlamaServerDescription;
use tauri::{App, AppHandle, Emitter, Manager, RunEvent};

use crate::startup::StartupReport;
use crate::system::{MachineMemory, RandomIds, SystemClock};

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
            commands::list_models,
            commands::remove_model,
            commands::search_models,
            commands::list_model_files,
            commands::gguf_versions,
            commands::check_model_file,
            commands::repository_page,
            commands::account,
            commands::token_pages,
            commands::save_token,
            commands::check_token,
            commands::delete_token,
            commands::list_downloads,
            commands::start_download,
            commands::pause_download,
            commands::resume_download,
            commands::cancel_download,
            commands::create_conversation,
            commands::list_conversations,
            commands::open_conversation,
            commands::rename_conversation,
            commands::delete_conversation,
            commands::send_message,
            commands::continue_reply,
            commands::retry_reply,
            commands::end_reasoning,
            commands::set_thinking,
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
/// up to date with the disk, sets up the model catalogue, and starts the
/// worker that keeps them, runs the model and downloads, its changes sent
/// to the window.
fn start_worker(app: &App) -> Result<ChatWorker, StartupError> {
    let data_folder = app.path().app_data_dir()?;
    let mut storage = startup::open_storage(&data_folder)?;
    // The keychain is not read before the token is needed.
    let keychain = KeychainStore::new(startup::keychain_name(cfg!(debug_assertions)));
    let keeper = Arc::new(TokenKeeper::new(keychain));
    // One connection to the hub for the catalogue and every downloader. It
    // sends nothing until the user searches or downloads.
    let client = HubClient::new(&HubOptions::default())?.with_token({
        let keeper = Arc::clone(&keeper);
        move || account::token_kept(&keeper)
    });
    let accounts = HubAccounts::new(client.clone());
    let pages = TokenPagesView {
        create: accounts.new_token_url(),
        manage: accounts.tokens_url(),
    };
    app.manage(Arc::new(Account::new(Arc::clone(&keeper), accounts, pages)));
    let models = startup::models_folder(&data_folder, cfg!(debug_assertions));
    // Several downloaders on the same folder: one fetches files on the
    // worker's transfer thread while the others measure or delete what
    // downloads left.
    let downloader = || HubDownloader::new(client.clone(), &models);
    startup::tidy_library(
        &mut storage.library,
        &mut downloader(),
        &mut storage.downloads,
    );
    let server = server_program();
    // Its clones share the chat templates already tried.
    let gguf_engine = LlamaServerDescription::new(server.clone());
    let pages = HubCatalog::new(client.clone());
    app.manage(Arc::new(Catalogue::new(
        HubCatalog::new(client.clone()),
        MachineMemory,
        downloader(),
        move |repository| pages.page_url(repository),
        Engines {
            gguf: Box::new(gguf_engine.clone()),
            safetensors: Box::new(CandleDescription::new()),
        },
        keeper,
    )));
    let ports = WorkerPorts {
        engine: Box::new(engines(server)),
        gguf_engine: Box::new(gguf_engine),
        memory: Box::new(MachineMemory),
        repository: Box::new(storage.conversations),
        library: Box::new(storage.library),
        clock: Box::new(SystemClock),
        ids: Box::new(RandomIds),
        transfers: Box::new(downloader()),
        downloads: Box::new(downloader()),
        download_list: Box::new(storage.downloads),
    };
    ChatWorker::spawn(ports, window_events(app.handle())).map_err(StartupError::Worker)
}

/// The worker's events, each sent to the window as the event the page
/// listens to. Sending fails only when the window is gone, and then no one
/// is left to tell.
fn window_events(app: &AppHandle) -> WorkerEvents {
    let (states, contexts) = (app.clone(), app.clone());
    let (downloads, library) = (app.clone(), app.clone());
    WorkerEvents {
        on_state: Box::new(move |change: StateChange| {
            let _ = states.emit(GENERATION_STATE_EVENT, StateChangeView::from(change));
        }),
        on_context: Box::new(move |conversation, used| {
            let _ = contexts.emit(CONTEXT_USE_EVENT, ContextUseView::new(conversation, used));
        }),
        on_downloads: Box::new(move |list: Vec<DownloadView>| {
            let _ = downloads.emit(DOWNLOADS_EVENT, list);
        }),
        on_library: Box::new(move || {
            let _ = library.emit(LIBRARY_EVENT, ());
        }),
    }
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
