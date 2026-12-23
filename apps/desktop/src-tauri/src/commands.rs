//! The Tauri commands, the frontend's only way into the app. Each one reads
//! its arguments, hands the request to the [`ChatWorker`] (or, for the
//! catalogue's searches and listings, to the [`Catalogue`]) and returns
//! its outcome; the logic lives there, where it is tested without a
//! window. A conversation is named by its id in text form, as the views
//! send it; a download by its repository and file name.
//!
//! Every command that waits for the worker is `async` and does its waiting
//! on Tauri's thread pool for blocking work: a plain command would run on
//! the main thread and freeze the window meanwhile.

use std::path::PathBuf;
use std::sync::Arc;

use tauri::State;
use tauri::async_runtime::spawn_blocking;
use tauri::ipc::Channel;

use crate::startup::StartupReport;
use crate::views::{parse_id, parse_key};
use crate::{
    Catalogue, ChatWorker, ConversationSummaryView, ConversationView, DownloadRequestView,
    DownloadView, ErrorCode, FormatView, LoadFailureView, LocalModelView, ModelFailureView,
    RepositoryFilesView, SearchPageView, StartupProblemView, VerdictView,
};

/// Resolves with why the app opened without its conversations, or `null`
/// when it has them. The page asks first, and shows the problem in place
/// of the chat: no other command works then. Answered at once, so it
/// needs no thread of its own.
#[tauri::command]
pub fn startup_problem(report: State<'_, StartupReport>) -> Option<StartupProblemView> {
    report.0.clone()
}

/// Adds the model at `path`, chosen by the user, to the library where it
/// is, and resolves with its entry: a GGUF file, or the folder of a
/// safetensors model.
#[tauri::command]
pub async fn import_model(
    path: PathBuf,
    worker: State<'_, ChatWorker>,
) -> Result<LocalModelView, ModelFailureView> {
    let worker = worker.inner().clone();
    in_blocking_pool(move || worker.import_model(path)).await
}

/// Loads the model of the library whose file or folder is at `path` in
/// place of the current model. Resolves once the model is loaded; the
/// failure says whether the current one stays loaded.
#[tauri::command]
pub async fn load_model(
    path: PathBuf,
    worker: State<'_, ChatWorker>,
) -> Result<(), LoadFailureView> {
    let worker = worker.inner().clone();
    in_blocking_pool(move || worker.load_model(path)).await
}

/// Resolves with every model of the library, in the order they were added.
#[tauri::command]
pub async fn list_models(worker: State<'_, ChatWorker>) -> Result<Vec<LocalModelView>, ErrorCode> {
    let worker = worker.inner().clone();
    in_blocking_pool(move || worker.list_models()).await
}

/// Takes the model at `path` out of the library, deleting its files when
/// it was downloaded; refused for the model loaded.
#[tauri::command]
pub async fn remove_model(path: PathBuf, worker: State<'_, ChatWorker>) -> Result<(), ErrorCode> {
    let worker = worker.inner().clone();
    in_blocking_pool(move || worker.remove_model(path)).await
}

/// Resolves with one page of the catalogue's repositories whose name
/// contains `text`, offering a model in `format` (in any when it is not
/// given), after the cursor `after` gave by the previous page. Waits for
/// the catalogue, over the network.
#[tauri::command]
pub async fn search_models(
    text: String,
    format: Option<FormatView>,
    after: Option<String>,
    catalogue: State<'_, Arc<Catalogue>>,
) -> Result<SearchPageView, ErrorCode> {
    let catalogue = Arc::clone(catalogue.inner());
    in_blocking_pool(move || catalogue.search(&text, format, after)).await
}

/// Resolves with the models of `repository` ("owner/name"), smallest
/// first, with whether LibrIA can run each and whether it fits in memory. Waits for the catalogue, over
/// the network.
#[tauri::command]
pub async fn list_model_files(
    repository: String,
    catalogue: State<'_, Arc<Catalogue>>,
) -> Result<RepositoryFilesView, ErrorCode> {
    let catalogue = Arc::clone(catalogue.inner());
    in_blocking_pool(move || catalogue.list_files(&repository)).await
}

/// Resolves with whether LibrIA can run the catalogue's model `file`, by its
/// first bytes: for the one the user is about to download, when the listing
/// could not judge it. Waits for the catalogue, over the network.
#[tauri::command]
pub async fn check_model_file(
    file: DownloadRequestView,
    catalogue: State<'_, Arc<Catalogue>>,
) -> Result<VerdictView, ErrorCode> {
    let catalogue = Arc::clone(catalogue.inner());
    in_blocking_pool(move || catalogue.check_file(&file)).await
}

/// Resolves with every download not ended yet, in the order asked.
#[tauri::command]
pub async fn list_downloads(worker: State<'_, ChatWorker>) -> Result<Vec<DownloadView>, ErrorCode> {
    let worker = worker.inner().clone();
    in_blocking_pool(move || worker.list_downloads()).await
}

/// Queues the download of the catalogue's model `file`, every one of its
/// files, whose licence the user accepted. Resolves at once; the
/// `downloads` event tells how it goes.
#[tauri::command]
pub async fn start_download(
    file: DownloadRequestView,
    worker: State<'_, ChatWorker>,
) -> Result<(), ErrorCode> {
    let package = file.package()?;
    let worker = worker.inner().clone();
    in_blocking_pool(move || worker.start_download(package, file.licence)).await
}

/// Pauses the download of `file` in `repository`, keeping what arrived.
#[tauri::command]
pub async fn pause_download(
    repository: String,
    file: String,
    worker: State<'_, ChatWorker>,
) -> Result<(), ErrorCode> {
    let key = parse_key(&repository, &file)?;
    let worker = worker.inner().clone();
    in_blocking_pool(move || worker.pause_download(key)).await
}

/// Queues the paused or failed download of `file` in `repository` again.
#[tauri::command]
pub async fn resume_download(
    repository: String,
    file: String,
    worker: State<'_, ChatWorker>,
) -> Result<(), ErrorCode> {
    let key = parse_key(&repository, &file)?;
    let worker = worker.inner().clone();
    in_blocking_pool(move || worker.resume_download(key)).await
}

/// Cancels the download of `file` in `repository` and deletes what arrived.
#[tauri::command]
pub async fn cancel_download(
    repository: String,
    file: String,
    worker: State<'_, ChatWorker>,
) -> Result<(), ErrorCode> {
    let key = parse_key(&repository, &file)?;
    let worker = worker.inner().clone();
    in_blocking_pool(move || worker.cancel_download(key)).await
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
async fn in_blocking_pool<T, E>(
    call: impl FnOnce() -> Result<T, E> + Send + 'static,
) -> Result<T, E>
where
    T: Send + 'static,
    E: From<ErrorCode> + Send + 'static,
{
    // Joining fails only if `call` panicked, which is a bug.
    spawn_blocking(call)
        .await
        .map_err(|_| ErrorCode::Internal)?
}
