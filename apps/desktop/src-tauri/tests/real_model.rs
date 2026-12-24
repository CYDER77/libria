//! The desktop worker driving the real llama.cpp engine: what `just dev`
//! does behind the window, without the window. Ignored by default because
//! it needs a model file: set LIBRIA_TEST_MODEL to the path of a GGUF chat
//! model and run `just test-model`.

// Clippy treats only `#[test]` functions as test code, not the helpers
// below; but this whole file is tests, where failing loudly is the point.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::PathBuf;
use std::sync::mpsc;

use libria_application::fakes::{
    FakeClock, FakeConversationRepository, FakeDownloadList, FakeIdGenerator, FakeModelDownloader,
    FakeSystemMemory,
};
use libria_desktop::{
    ChatWorker, InterruptionView, MessageView, RoleView, WorkerEvents, WorkerPorts, engines,
    server_program,
};
use libria_domain::{ConversationId, ThinkingChoice};
use libria_llama_server::LlamaServerDescription;
use libria_store::SqliteModelLibrary;
use tempfile::TempDir;
use uuid::Uuid;

/// A worker with the real engine and the model imported into a library of
/// its own and loaded, as the app does it, and a new conversation in it.
/// The library's folder is removed once dropped.
fn loaded_worker() -> (ChatWorker, ConversationId, TempDir) {
    let path = std::env::var_os("LIBRIA_TEST_MODEL")
        .map(PathBuf::from)
        .expect("LIBRIA_TEST_MODEL must hold the path of a GGUF chat model");
    let folder = TempDir::new().unwrap();
    let library = SqliteModelLibrary::open(&folder.path().join("libria.db")).unwrap();
    let program = server_program();
    let downloader = FakeModelDownloader::default();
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
    let worker = ChatWorker::spawn(ports, WorkerEvents::default()).unwrap();
    worker.import_model(path.clone()).unwrap();
    worker.load_model(path).unwrap();
    let created = worker
        .create_conversation(ThinkingChoice::default())
        .unwrap();
    let id = ConversationId::from_uuid(Uuid::parse_str(&created.id).unwrap());
    (worker, id, folder)
}

fn last_message(worker: &ChatWorker, id: ConversationId) -> MessageView {
    worker
        .open_conversation(id)
        .unwrap()
        .messages
        .pop()
        .unwrap()
}

#[test]
#[ignore = "needs a real model: set LIBRIA_TEST_MODEL and run `just test-model`"]
fn a_reply_from_a_real_model_is_streamed_and_kept() {
    let (worker, id, _folder) = loaded_worker();
    let (sender, chunks) = mpsc::channel();

    worker
        .send_message(
            id,
            "What is the capital of France? Answer in one short sentence.".to_owned(),
            move |_, chunk| sender.send(chunk.to_owned()).unwrap(),
        )
        .unwrap();

    let streamed: String = chunks.try_iter().collect();
    let reply = last_message(&worker, id);
    assert!(streamed.contains("Paris"), "unexpected reply: {streamed:?}");
    assert_eq!(reply.role, RoleView::Assistant);
    assert_eq!(reply.text, streamed);
    assert_eq!(reply.interruption, None);
}

#[test]
#[ignore = "needs a real model: set LIBRIA_TEST_MODEL and run `just test-model`"]
fn a_real_reply_stops_when_asked() {
    let (worker, id, _folder) = loaded_worker();
    let stopper = worker.clone();
    let (sender, chunks) = mpsc::channel();

    worker
        .send_message(
            id,
            "Write a long story about a lighthouse keeper.".to_owned(),
            move |_, chunk| {
                sender.send(chunk.to_owned()).unwrap();
                stopper.stop_generation(id).unwrap();
            },
        )
        .unwrap();

    let streamed: Vec<String> = chunks.try_iter().collect();
    let reply = last_message(&worker, id);
    assert_eq!(streamed.len(), 1, "chunks after the stop: {streamed:?}");
    assert_eq!(reply.text, streamed.concat());
    assert_eq!(reply.interruption, Some(InterruptionView::Stopped));
}
