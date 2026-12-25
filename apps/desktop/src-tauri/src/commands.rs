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

use libria_domain::ReplyPart;
use tauri::State;
use tauri::async_runtime::spawn_blocking;
use tauri::ipc::Channel;

use crate::startup::StartupReport;
use crate::views::{parse_id, parse_key};
use crate::{
    Account, AccountView, Catalogue, ChatWorker, CheckedFileView, ChunkView,
    ConversationSummaryView, ConversationView, DownloadRequestView, DownloadView, ErrorCode,
    FormatView, LoadFailureView, LoadedModelView, LocalModelView, ModelFailureView,
    RemoteModelView, RepositoryFilesView, SearchPageView, StartupProblemView, ThinkingChoiceView,
    TokenPagesView,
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
/// place of the current model. Resolves once the model is loaded, with what
/// can be asked of its thinking and what it runs with; the failure says
/// whether the current one stays loaded.
#[tauri::command]
pub async fn load_model(
    path: PathBuf,
    worker: State<'_, ChatWorker>,
) -> Result<LoadedModelView, LoadFailureView> {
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

/// Resolves with the few GGUF versions of the model of `repository`
/// ("owner/name") that LibrIA may run, the most downloaded first, none when
/// there is none. Waits for the catalogue, over the network.
#[tauri::command]
pub async fn gguf_versions(
    repository: String,
    catalogue: State<'_, Arc<Catalogue>>,
) -> Result<Vec<RemoteModelView>, ErrorCode> {
    let catalogue = Arc::clone(catalogue.inner());
    in_blocking_pool(move || catalogue.gguf_versions(&repository)).await
}

/// Resolves with what the first bytes of the catalogue's model `file` tell of
/// it, or null when they tell nothing: for the one the user is about to
/// download, when the listing says it is worth checking. Waits for the
/// catalogue, over the network.
#[tauri::command]
pub async fn check_model_file(
    file: DownloadRequestView,
    catalogue: State<'_, Arc<Catalogue>>,
) -> Result<Option<CheckedFileView>, ErrorCode> {
    let catalogue = Arc::clone(catalogue.inner());
    in_blocking_pool(move || catalogue.check_file(&file)).await
}

/// Resolves with the address of the page of `repository` ("owner/name") on
/// the catalogue's site, where the user accepts its terms.
#[tauri::command]
pub fn repository_page(
    repository: String,
    catalogue: State<'_, Arc<Catalogue>>,
) -> Result<String, ErrorCode> {
    catalogue.repository_page(&repository)
}

/// Resolves with the user's account on the catalogue, or null when they gave
/// no token. Nothing goes online, but the keychain may ask to be unlocked.
#[tauri::command]
pub async fn account(account: State<'_, Arc<Account>>) -> Result<Option<AccountView>, ErrorCode> {
    let account = Arc::clone(account.inner());
    in_blocking_pool(move || account.read()).await
}

/// Resolves with the addresses where the user makes and revokes tokens.
#[tauri::command]
pub fn token_pages(account: State<'_, Arc<Account>>) -> TokenPagesView {
    account.token_pages()
}

/// Keeps `token`, which the user pasted, in the system's keychain, once the
/// catalogue said whose it is; resolves with that account. Waits for the
/// catalogue, over the network.
#[tauri::command]
pub async fn save_token(
    token: String,
    account: State<'_, Arc<Account>>,
) -> Result<AccountView, ErrorCode> {
    let account = Arc::clone(account.inner());
    in_blocking_pool(move || account.save_token(&token)).await
}

/// Resolves with the account of the token kept, as the catalogue describes it
/// now, or null when there is none. Waits for the catalogue, over the
/// network.
#[tauri::command]
pub async fn check_token(
    account: State<'_, Arc<Account>>,
) -> Result<Option<AccountView>, ErrorCode> {
    let account = Arc::clone(account.inner());
    in_blocking_pool(move || account.check_token()).await
}

/// Deletes the user's token from the system's keychain.
#[tauri::command]
pub async fn delete_token(account: State<'_, Arc<Account>>) -> Result<(), ErrorCode> {
    let account = Arc::clone(account.inner());
    in_blocking_pool(move || account.delete_token()).await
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

/// Starts a new, empty conversation, where the model thinks before it
/// answers as `thinking` says, and resolves with it.
#[tauri::command]
pub async fn create_conversation(
    thinking: ThinkingChoiceView,
    worker: State<'_, ChatWorker>,
) -> Result<ConversationView, ErrorCode> {
    let worker = worker.inner().clone();
    in_blocking_pool(move || worker.create_conversation(thinking.into())).await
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
/// streams the reply through `on_chunk`, one piece per message, in order,
/// each with the part of the reply it belongs to. The reply may wait behind other conversations first. Resolves
/// once the reply has ended, or once it was withdrawn before starting.
#[tauri::command]
pub async fn send_message(
    conversation_id: String,
    text: String,
    on_chunk: Channel<ChunkView>,
    worker: State<'_, ChatWorker>,
) -> Result<(), ErrorCode> {
    let id = parse_id(&conversation_id)?;
    let worker = worker.inner().clone();
    in_blocking_pool(move || worker.send_message(id, text, forward_to(on_chunk))).await
}

/// Has the model go on with its last reply in the conversation
/// `conversation_id`, which its length had cut, and streams the rest
/// through `on_chunk` as `send_message` does.
#[tauri::command]
pub async fn continue_reply(
    conversation_id: String,
    on_chunk: Channel<ChunkView>,
    worker: State<'_, ChatWorker>,
) -> Result<(), ErrorCode> {
    let id = parse_id(&conversation_id)?;
    let worker = worker.inner().clone();
    in_blocking_pool(move || worker.continue_reply(id, forward_to(on_chunk))).await
}

/// Asks the model again for the answer the last message of the
/// conversation `conversation_id` did not get, and streams it through
/// `on_chunk` as `send_message` does.
#[tauri::command]
pub async fn retry_reply(
    conversation_id: String,
    on_chunk: Channel<ChunkView>,
    worker: State<'_, ChatWorker>,
) -> Result<(), ErrorCode> {
    let id = parse_id(&conversation_id)?;
    let worker = worker.inner().clone();
    in_blocking_pool(move || worker.retry_reply(id, forward_to(on_chunk))).await
}

/// Hands each piece of a reply to the page.
fn forward_to(on_chunk: Channel<ChunkView>) -> impl FnMut(ReplyPart, &str) + Send + 'static {
    move |part, text| {
        // Fails only when the window is gone, and then no one is left to
        // show the piece to.
        let _ = on_chunk.send(ChunkView::new(part, text));
    }
}

/// Asks the reply being written in the conversation `conversation_id` to
/// end its reasoning and answer. Resolves at once.
#[tauri::command]
pub async fn end_reasoning(
    conversation_id: String,
    worker: State<'_, ChatWorker>,
) -> Result<(), ErrorCode> {
    let id = parse_id(&conversation_id)?;
    let worker = worker.inner().clone();
    in_blocking_pool(move || worker.end_reasoning(id)).await
}

/// Changes how the model thinks before its next replies in the conversation
/// `conversation_id`.
#[tauri::command]
pub async fn set_thinking(
    conversation_id: String,
    thinking: ThinkingChoiceView,
    worker: State<'_, ChatWorker>,
) -> Result<(), ErrorCode> {
    let id = parse_id(&conversation_id)?;
    let worker = worker.inner().clone();
    in_blocking_pool(move || worker.set_thinking(id, thinking.into())).await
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
