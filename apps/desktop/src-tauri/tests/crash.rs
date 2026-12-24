//! The conversations survive the app being killed in the middle of a reply
//! (a crash, a power cut of the process, `kill -9`): the next start finds
//! the database whole, the user's message kept, and the conversation ready
//! for the next one. Only the reply being written is lost.
//!
//! The app is played by this very test executable, started again as a
//! child process that runs only [`app_writing_an_endless_reply`]. Killing a
//! thread would not do: the operating system only ends whole processes
//! abruptly.

// Clippy treats only `#[test]` functions as test code, not the helpers
// below; but this whole file is tests, where failing loudly is the point.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::Duration;
use std::{env, thread};

use libria_application::fakes::{
    FakeClock, FakeDownloadList, FakeEngine, FakeEngineDescription, FakeIdGenerator,
    FakeModelDownloader, FakeModelLibrary, FakeSystemMemory, gguf_abilities,
};
use libria_application::ports::{
    InferenceEngine, InferenceError, NextStep, OnChunk, StopReason, ThinkingControls,
};
use libria_desktop::{ChatWorker, MessageView, RoleView, WorkerEvents, WorkerPorts};
use libria_domain::{
    ConversationId, GenerationParams, Message, ModelDescriptor, ModelSettings, ReplyPart,
    ThinkingChoice,
};
use libria_store::SqliteConversationRepository;
use tempfile::TempDir;
use uuid::Uuid;

/// Where the parent tells the child which database file to use.
const DATABASE_VARIABLE: &str = "LIBRIA_CRASH_TEST_DATABASE";

/// What the child prints once the model is writing the reply.
const WRITING: &str = "the model is writing";

/// How long the parent waits for the child to start writing.
const TIME_LIMIT: Duration = Duration::from_secs(30);

/// An engine whose replies never end on their own: it writes "word "
/// again and again until it is stopped.
struct EndlessEngine;

impl InferenceEngine for EndlessEngine {
    fn load_model(&mut self, _model: &ModelDescriptor) -> Result<(), InferenceError> {
        Ok(())
    }

    fn check_model(&self, _: &ModelDescriptor, _: u64) -> Result<(), InferenceError> {
        Ok(())
    }

    fn held_bytes(&self) -> u64 {
        0
    }

    fn unload_model(&mut self) {}

    fn loaded_model(&self) -> Option<&ModelDescriptor> {
        None
    }

    fn thinking_controls(&self) -> ThinkingControls {
        ThinkingControls::default()
    }

    fn settings(&self) -> Option<ModelSettings> {
        None
    }

    fn count_tokens(
        &mut self,
        _messages: &[Message],
        _params: GenerationParams,
    ) -> Result<u32, InferenceError> {
        Err(InferenceError::NoModelLoaded)
    }

    fn generate(
        &mut self,
        _messages: &[Message],
        _params: GenerationParams,
        on_chunk: &mut OnChunk<'_>,
    ) -> Result<StopReason, InferenceError> {
        while on_chunk(ReplyPart::Answer, "word ") != NextStep::Stop {
            thread::sleep(Duration::from_millis(1));
        }
        Ok(StopReason::Cancelled)
    }
}

fn worker(engine: impl InferenceEngine + Send + 'static, database: &Path) -> ChatWorker {
    let downloader = FakeModelDownloader::default();
    let ports = WorkerPorts {
        engine: Box::new(engine),
        gguf_engine: Box::new(FakeEngineDescription::new(gguf_abilities())),
        memory: Box::new(FakeSystemMemory::unknown()),
        repository: Box::new(SqliteConversationRepository::open(database).unwrap()),
        library: Box::new(FakeModelLibrary::default()),
        clock: Box::new(FakeClock::default()),
        ids: Box::new(FakeIdGenerator::default()),
        transfers: Box::new(downloader.clone()),
        downloads: Box::new(downloader),
        download_list: Box::new(FakeDownloadList::default()),
    };
    ChatWorker::spawn(ports, WorkerEvents::default()).unwrap()
}

fn user(text: &str) -> MessageView {
    MessageView {
        role: RoleView::User,
        text: text.to_owned(),
        reasoning: None,
        interruption: None,
    }
}

/// The child process: the app with a conversation whose reply never ends.
/// It says when the model is writing, then waits to be killed. Ignored
/// unless the parent test starts it.
#[test]
#[ignore = "the app killed by `a_kill_during_a_reply_loses_only_that_reply`, which starts it"]
fn app_writing_an_endless_reply() {
    let database = PathBuf::from(env::var_os(DATABASE_VARIABLE).expect("started by the parent"));
    let app = worker(EndlessEngine, &database);
    let created = app.create_conversation(ThinkingChoice::default()).unwrap();
    let id = ConversationId::from_uuid(Uuid::parse_str(&created.id).unwrap());
    let mut told = false;

    let _ = app.send_message(id, "Tell me a story".to_owned(), move |_, _| {
        if !told {
            told = true;
            println!("{WRITING}");
            std::io::stdout().flush().unwrap();
        }
    });
}

/// Starts the child app on `database` and kills it as soon as the model
/// writes its reply.
fn kill_the_app_during_a_reply(database: &Path) {
    let mut app = Command::new(env::current_exe().unwrap())
        .args([
            "--exact",
            "app_writing_an_endless_reply",
            "--ignored",
            "--nocapture",
        ])
        .env(DATABASE_VARIABLE, database)
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let output = BufReader::new(app.stdout.take().unwrap());
    let (writing, is_writing) = mpsc::channel();
    thread::spawn(move || {
        for line in output.lines() {
            if line.unwrap() == WRITING {
                let _ = writing.send(());
            }
        }
    });

    let started = is_writing.recv_timeout(TIME_LIMIT);
    // Abrupt on every system: SIGKILL on Unix, TerminateProcess on Windows.
    app.kill().unwrap();
    app.wait().unwrap();
    started.expect("the app never started writing its reply");
}

#[test]
fn a_kill_during_a_reply_loses_only_that_reply() {
    let folder = TempDir::new().unwrap();
    let database = folder.path().join("libria.db");

    kill_the_app_during_a_reply(&database);

    let app = worker(FakeEngine::replying(&["Once upon a time."]), &database);
    let listed = app.list_conversations().unwrap();
    assert_eq!(listed.len(), 1);
    let id = ConversationId::from_uuid(Uuid::parse_str(&listed[0].id).unwrap());
    assert_eq!(
        app.open_conversation(id).unwrap().messages,
        [user("Tell me a story")]
    );
    app.send_message(id, "Are you there?".to_owned(), |_, _| {})
        .unwrap();
    let texts: Vec<String> = app
        .open_conversation(id)
        .unwrap()
        .messages
        .into_iter()
        .map(|message| message.text)
        .collect();
    assert_eq!(
        texts,
        ["Tell me a story", "Are you there?", "Once upon a time."]
    );
}
