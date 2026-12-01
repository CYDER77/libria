//! The desktop worker driving the real llama.cpp engine: what `just dev`
//! does behind the window, without the window. Ignored by default because
//! it needs a model file: set LIBRIA_TEST_MODEL to the path of a GGUF chat
//! model and run `just test-model`.

// Clippy treats only `#[test]` functions as test code, not the helpers
// below; but this whole file is tests, where failing loudly is the point.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::PathBuf;
use std::sync::mpsc;

use libria_application::fakes::{FakeClock, FakeConversationRepository, FakeIdGenerator};
use libria_desktop::{ChatWorker, MessageView, RoleView};
use libria_llama::{LlamaEngine, LlamaSettings};

fn loaded_worker() -> ChatWorker {
    let path = std::env::var_os("LIBRIA_TEST_MODEL")
        .map(PathBuf::from)
        .expect("LIBRIA_TEST_MODEL must hold the path of a GGUF chat model");
    let engine = LlamaEngine::new(LlamaSettings::default());
    let worker = ChatWorker::spawn(
        engine,
        FakeConversationRepository::default(),
        FakeClock::default(),
        FakeIdGenerator::default(),
    )
    .unwrap();
    worker.load_model(path).unwrap();
    worker
}

fn last_message(worker: &ChatWorker) -> MessageView {
    worker.conversation().unwrap().messages.pop().unwrap()
}

#[test]
#[ignore = "needs a real model: set LIBRIA_TEST_MODEL and run `just test-model`"]
fn a_reply_from_a_real_model_is_streamed_and_kept() {
    let worker = loaded_worker();
    let (sender, chunks) = mpsc::channel();

    worker
        .send_message(
            "What is the capital of France? Answer in one short sentence.".to_owned(),
            move |chunk: &str| sender.send(chunk.to_owned()).unwrap(),
        )
        .unwrap();

    let streamed: String = chunks.try_iter().collect();
    let reply = last_message(&worker);
    assert!(streamed.contains("Paris"), "unexpected reply: {streamed:?}");
    assert_eq!(reply.role, RoleView::Assistant);
    assert_eq!(reply.text, streamed);
    assert!(!reply.interrupted);
}

#[test]
#[ignore = "needs a real model: set LIBRIA_TEST_MODEL and run `just test-model`"]
fn a_real_reply_stops_when_asked() {
    let worker = loaded_worker();
    let stopper = worker.clone();
    let (sender, chunks) = mpsc::channel();

    worker
        .send_message(
            "Write a long story about a lighthouse keeper.".to_owned(),
            move |chunk: &str| {
                sender.send(chunk.to_owned()).unwrap();
                stopper.stop_generation();
            },
        )
        .unwrap();

    let streamed: Vec<String> = chunks.try_iter().collect();
    let reply = last_message(&worker);
    assert_eq!(streamed.len(), 1, "chunks after the stop: {streamed:?}");
    assert_eq!(reply.text, streamed.concat());
    assert!(reply.interrupted);
}
