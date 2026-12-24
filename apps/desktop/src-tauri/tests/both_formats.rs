//! The desktop worker with the app's own engines, chatting with a GGUF
//! model and then with a safetensors model in the same session, as a user
//! switching models in the window would. Ignored by default because it
//! needs both models: set LIBRIA_TEST_MODEL to the path of a GGUF chat
//! model and LIBRIA_TEST_SAFETENSORS_MODEL to the folder of a safetensors
//! one, and run `just test-both-formats`.

// Clippy treats only `#[test]` functions as test code, not the helpers
// below; but this whole file is tests, where failing loudly is the point.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::path::PathBuf;

use libria_application::fakes::{
    FakeClock, FakeConversationRepository, FakeDownloadList, FakeIdGenerator, FakeModelDownloader,
    FakeSystemMemory,
};
use libria_desktop::{
    ChatWorker, FormatView, RoleView, WorkerEvents, WorkerPorts, engines, server_program,
};
use libria_domain::{ConversationId, ThinkingChoice};
use libria_llama_server::LlamaServerDescription;
use libria_store::SqliteModelLibrary;
use tempfile::TempDir;
use uuid::Uuid;

const QUESTION: &str = "What is the capital of France? Answer in one short sentence.";

fn model_path(variable: &str) -> PathBuf {
    std::env::var_os(variable)
        .map(PathBuf::from)
        .unwrap_or_else(|| panic!("{variable} must name a chat model"))
}

/// A worker with the app's engines and a library of its own, removed once
/// the folder is dropped.
fn worker() -> (ChatWorker, TempDir) {
    let folder = TempDir::new().unwrap();
    let library = SqliteModelLibrary::open(&folder.path().join("libria.db")).unwrap();
    let downloader = FakeModelDownloader::default();
    let program = server_program();
    let ports = WorkerPorts {
        engine: Box::new(engines(program.clone())),
        gguf_engine: Box::new(LlamaServerDescription::new(program)),
        memory: Box::new(FakeSystemMemory::unknown()),
        repository: Box::new(FakeConversationRepository::default()),
        library: Box::new(library),
        clock: Box::new(FakeClock::default()),
        ids: Box::new(FakeIdGenerator::default()),
        transfers: Box::new(downloader.clone()),
        downloads: Box::new(downloader),
        download_list: Box::new(FakeDownloadList::default()),
    };
    (
        ChatWorker::spawn(ports, WorkerEvents::default()).unwrap(),
        folder,
    )
}

/// Asks [`QUESTION`] in a new conversation and gives the reply.
fn ask(worker: &ChatWorker) -> String {
    let created = worker
        .create_conversation(ThinkingChoice::default())
        .unwrap();
    let id = ConversationId::from_uuid(Uuid::parse_str(&created.id).unwrap());
    worker
        .send_message(id, QUESTION.to_owned(), |_, _| {})
        .unwrap();
    let reply = worker
        .open_conversation(id)
        .unwrap()
        .messages
        .pop()
        .unwrap();
    assert_eq!(reply.role, RoleView::Assistant);
    reply.text
}

#[test]
#[ignore = "needs a GGUF and a safetensors model: run `just test-both-formats`"]
fn one_session_chats_with_a_gguf_model_then_with_a_safetensors_model() {
    let (worker, _folder) = worker();
    let gguf = worker
        .import_model(model_path("LIBRIA_TEST_MODEL"))
        .unwrap();
    let safetensors = worker
        .import_model(model_path("LIBRIA_TEST_SAFETENSORS_MODEL"))
        .unwrap();
    assert_eq!(gguf.format, FormatView::Gguf);
    assert_eq!(safetensors.format, FormatView::Safetensors);

    worker.load_model(PathBuf::from(&gguf.path)).unwrap();
    let from_gguf = ask(&worker);
    worker.load_model(PathBuf::from(&safetensors.path)).unwrap();
    let from_safetensors = ask(&worker);

    assert!(from_gguf.contains("Paris"), "GGUF reply: {from_gguf:?}");
    assert!(
        from_safetensors.contains("Paris"),
        "safetensors reply: {from_safetensors:?}"
    );
}
