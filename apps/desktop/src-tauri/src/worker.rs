//! The [`ChatWorker`]: the two threads behind the commands.
//!
//! The *coordinator* thread owns the conversations (repository, clock, id
//! generator), the library of model files and the [`GenerationQueue`],
//! and answers every request at once. The *engine* thread owns the
//! inference engine and only does the slow work: loading a model, writing
//! a reply. While the engine reads a long conversation or loads a model,
//! the coordinator keeps listing, opening, renaming, importing and
//! queueing. The two talk over channels, and each
//! thread is the only one to touch what it owns, so nothing needs a lock.

use std::io;
use std::panic::{self, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread;
use std::time::Duration;

use libria_application::ApplicationError;
use libria_application::ports::{
    Clock, ConversationRepository, IdGenerator, InferenceEngine, InferenceError, LibraryError,
    ModelLibrary, ReplyListener, RepositoryError,
};
use libria_application::queue::{GenerationQueue, StateChange};
use libria_application::use_cases::{self, ReplyJob, WrittenReply};
use libria_domain::{ConversationId, GenerationParams, LocalModel};

use crate::{ConversationSummaryView, ConversationView, ErrorCode, LocalModelView};

/// A handle to the threads that own the inference engine and the
/// conversations, so that no slow work runs on the thread that draws the
/// window.
///
/// Every method waits for the answer, so call them from a thread that may
/// block. Most are answered at once, even while a reply is written;
/// [`ChatWorker::load_model`] waits for the load, and
/// [`ChatWorker::send_message`] for the reply. Clones are cheap and all
/// talk to the same threads, which run until the app exits.
#[derive(Clone)]
pub struct ChatWorker {
    /// Where requests are posted; the coordinator handles them in order.
    requests: Sender<Request>,
}

/// Receives each piece of a reply as soon as it is written.
type ChunkSink = Box<dyn FnMut(&str) + Send>;

/// Where the coordinator posts the outcome of a request.
type Answer<T> = Sender<Result<T, ErrorCode>>;

/// How [`ChatWorker::shut_down`] ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shutdown {
    /// Every reply was recorded and the conversations' storage closed.
    Complete,
    /// The reply being written did not stop in time: the engine was still
    /// reading its conversation, which cannot be interrupted. Its user's
    /// message is stored; the reply is lost.
    TimedOut,
}

/// What the coordinator is asked: by a handle, each request carrying the
/// sender on which to post its answer, or by the engine thread, which
/// reports the end of its work.
enum Request {
    ImportModel {
        path: PathBuf,
        answer: Answer<LocalModelView>,
    },
    LoadModel {
        path: PathBuf,
        answer: Answer<()>,
    },
    CreateConversation {
        answer: Answer<ConversationView>,
    },
    ListConversations {
        answer: Answer<Vec<ConversationSummaryView>>,
    },
    OpenConversation {
        id: ConversationId,
        answer: Answer<ConversationView>,
    },
    RenameConversation {
        id: ConversationId,
        title: String,
        answer: Answer<()>,
    },
    DeleteConversation {
        id: ConversationId,
        answer: Answer<()>,
    },
    SendMessage {
        id: ConversationId,
        text: String,
        waiter: Waiter,
    },
    StopGeneration {
        id: ConversationId,
        answer: Answer<()>,
    },
    /// The app closes; `done` hears once everything is recorded and closed.
    ShutDown {
        done: Sender<()>,
    },
    /// From the engine thread: a load has ended.
    ModelLoaded {
        outcome: Result<(), ApplicationError>,
        answer: Answer<()>,
    },
    /// From the engine thread: a reply has been written, or stopped.
    ReplyWritten(WrittenReply<Waiter>),
    /// From the engine thread: it panicked and has stopped.
    EngineStopped,
}

/// What the engine thread is asked to do.
enum EngineJob {
    Load {
        model: LocalModel,
        answer: Answer<()>,
    },
    Write(ReplyJob<Waiter>),
}

/// The handle waiting for a reply: it gets the reply's pieces on the
/// engine thread as they are written, then the outcome.
struct Waiter {
    on_chunk: ChunkSink,
    answer: Answer<()>,
}

impl ReplyListener for Waiter {
    fn on_chunk(&mut self, chunk: &str) {
        (self.on_chunk)(chunk);
    }

    fn on_end(self, outcome: Result<(), ApplicationError>) {
        // Fails only when the handle no longer waits; no one is left to tell.
        let _ = self.answer.send(outcome.map_err(error_code));
    }
}

impl ChatWorker {
    /// Starts the coordinator thread, which takes the repository, clock
    /// and id generator that keep the conversations, and the library of
    /// model files, and the engine thread, which takes the engine.
    /// `on_state` hears every change of a conversation's generation state,
    /// on the coordinator thread. Fails only when the operating system
    /// cannot start a thread.
    pub fn spawn(
        engine: impl InferenceEngine + Send + 'static,
        repository: impl ConversationRepository + Send + 'static,
        library: impl ModelLibrary + Send + 'static,
        clock: impl Clock + Send + 'static,
        ids: impl IdGenerator + Send + 'static,
        on_state: impl FnMut(StateChange) + Send + 'static,
    ) -> io::Result<Self> {
        let (requests, inbox) = mpsc::channel();
        let (jobs, engine_inbox) = mpsc::channel();
        let reports = requests.clone();
        thread::Builder::new()
            .name("libria-engine".to_owned())
            .spawn(move || run_engine(Box::new(engine), engine_inbox, reports))?;
        let coordinator = Coordinator {
            repository: Box::new(repository),
            library: Box::new(library),
            clock: Box::new(clock),
            ids: Box::new(ids),
            queue: GenerationQueue::new(),
            engine: jobs,
            on_state: Box::new(on_state),
            closing: None,
        };
        thread::Builder::new()
            .name("libria-chat".to_owned())
            .spawn(move || coordinator.run(inbox))?;
        Ok(Self { requests })
    }

    /// Adds the model file at `path`, on the user's disk, to the library
    /// where it is, once checked to be a GGUF file, and returns its entry.
    /// A file already in the library is given as it is.
    pub fn import_model(&self, path: PathBuf) -> Result<LocalModelView, ErrorCode> {
        self.ask(|answer| Request::ImportModel { path, answer })
    }

    /// Loads the model of the library whose file is at `path` in place of
    /// the current model, and returns once it is loaded. Refused with
    /// [`ErrorCode::ModelNotInLibrary`] when no model of the library has
    /// this path, and with [`ErrorCode::ModelInUse`] while a reply is
    /// queued or being written.
    pub fn load_model(&self, path: PathBuf) -> Result<(), ErrorCode> {
        self.ask(|answer| Request::LoadModel { path, answer })
    }

    /// Starts a new, empty conversation and returns it.
    pub fn create_conversation(&self) -> Result<ConversationView, ErrorCode> {
        self.ask(|answer| Request::CreateConversation { answer })
    }

    /// Every conversation, the most recently updated first.
    pub fn list_conversations(&self) -> Result<Vec<ConversationSummaryView>, ErrorCode> {
        self.ask(|answer| Request::ListConversations { answer })
    }

    /// The conversation `id` as it is stored, and whether a reply is
    /// queued or being written for it.
    pub fn open_conversation(&self, id: ConversationId) -> Result<ConversationView, ErrorCode> {
        self.ask(|answer| Request::OpenConversation { id, answer })
    }

    /// Gives the conversation `id` the title the user chose, even while
    /// its reply is written.
    pub fn rename_conversation(&self, id: ConversationId, title: String) -> Result<(), ErrorCode> {
        self.ask(|answer| Request::RenameConversation { id, title, answer })
    }

    /// Deletes the conversation `id` for good. A reply waiting for it is
    /// withdrawn; one being written is stopped and dropped.
    pub fn delete_conversation(&self, id: ConversationId) -> Result<(), ErrorCode> {
        self.ask(|answer| Request::DeleteConversation { id, answer })
    }

    /// Appends the user's `text` to the conversation `id` and has the model
    /// reply, after the replies asked for before it, handing each piece of
    /// the reply to `on_chunk` as soon as it is written. Returns once the
    /// reply has ended (finished, stopped or failed), or once it was
    /// withdrawn before starting.
    pub fn send_message(
        &self,
        id: ConversationId,
        text: String,
        on_chunk: impl FnMut(&str) + Send + 'static,
    ) -> Result<(), ErrorCode> {
        let on_chunk: ChunkSink = Box::new(on_chunk);
        self.ask(|answer| Request::SendMessage {
            id,
            text,
            waiter: Waiter { on_chunk, answer },
        })
    }

    /// Withdraws the reply waiting in the conversation `id`, or asks the
    /// one being written to stop after its current piece; that text is
    /// kept as an interrupted reply. Does nothing when no reply is asked
    /// for, and returns at once.
    pub fn stop_generation(&self, id: ConversationId) -> Result<(), ErrorCode> {
        self.ask(|answer| Request::StopGeneration { id, answer })
    }

    /// Readies the worker for the app to exit, and returns once it is done
    /// or `patience` has passed: withdraws the replies that wait, stops the
    /// one being written and records it as interrupted, then closes the
    /// conversations' storage. The worker answers no request afterwards.
    ///
    /// The engine can only stop between two pieces of a reply, and before
    /// the first one it may read a long conversation for seconds; hence
    /// the limit, after which the app may exit anyway.
    pub fn shut_down(&self, patience: Duration) -> Shutdown {
        let (done, finished) = mpsc::channel();
        if self.requests.send(Request::ShutDown { done }).is_err() {
            // The coordinator has stopped already, closing the storage.
            return Shutdown::Complete;
        }
        match finished.recv_timeout(patience) {
            // Dropped without a word: the coordinator stopped all the same.
            Ok(()) | Err(RecvTimeoutError::Disconnected) => Shutdown::Complete,
            Err(RecvTimeoutError::Timeout) => Shutdown::TimedOut,
        }
    }

    /// Posts a request and waits for the coordinator's answer.
    fn ask<T>(&self, request: impl FnOnce(Answer<T>) -> Request) -> Result<T, ErrorCode> {
        let (answer, answered) = mpsc::channel();
        // Both steps fail only when the coordinator has stopped.
        self.requests
            .send(request(answer))
            .map_err(|_| ErrorCode::EngineStopped)?;
        answered.recv().map_err(|_| ErrorCode::EngineStopped)?
    }
}

/// What lives on the coordinator thread.
///
/// The ports are boxed trait objects (`Box<dyn …>`) rather than generic
/// parameters: the use cases take them as `dyn` anyway, and the struct
/// stays readable with all of them.
struct Coordinator {
    repository: Box<dyn ConversationRepository + Send>,
    library: Box<dyn ModelLibrary + Send>,
    clock: Box<dyn Clock + Send>,
    ids: Box<dyn IdGenerator + Send>,
    queue: GenerationQueue<Waiter>,
    /// Where jobs for the engine thread are posted.
    engine: Sender<EngineJob>,
    on_state: Box<dyn FnMut(StateChange) + Send>,
    /// Set once the app closes: who waits for the worker to be done.
    closing: Option<Sender<()>>,
}

impl Coordinator {
    /// Handles requests one at a time, starting the next reply and pushing
    /// the state changes after each, until the engine thread has stopped or
    /// the app closes and no reply is being written any more. Leaving drops
    /// every waiting handle, which then hears [`ErrorCode::EngineStopped`],
    /// and closes the repository.
    fn run(mut self, inbox: Receiver<Request>) {
        for request in inbox {
            if let Request::EngineStopped = request {
                break;
            }
            self.handle(request);
            // Once closing, no new reply starts.
            if self.closing.is_none() {
                self.start_next_reply();
            }
            for change in self.queue.take_state_changes() {
                (self.on_state)(change);
            }
            if self.closing.is_some() && !self.queue.is_writing() {
                break;
            }
        }
        let closing = self.closing.take();
        // Dropping the repository closes it; only then is the caller told,
        // since the process may exit as soon as it hears.
        drop(self);
        if let Some(done) = closing {
            // Fails only when the caller gave up waiting.
            let _ = done.send(());
        }
    }

    fn handle(&mut self, request: Request) {
        // Posting an answer fails only when the handle no longer waits for
        // it; there is then no one to tell, so the failure is ignored.
        match request {
            Request::ImportModel { path, answer } => {
                let _ = answer.send(self.import_model(&path));
            }
            Request::LoadModel { path, answer } => self.load_model(&path, answer),
            Request::ModelLoaded { outcome, answer } => {
                self.queue.end_model_load();
                let _ = answer.send(outcome.map_err(error_code));
            }
            Request::CreateConversation { answer } => {
                let _ = answer.send(self.create_conversation());
            }
            Request::ListConversations { answer } => {
                let _ = answer.send(self.list_conversations());
            }
            Request::OpenConversation { id, answer } => {
                let _ = answer.send(self.open_conversation(id));
            }
            Request::RenameConversation { id, title, answer } => {
                let renamed = use_cases::rename_conversation(self.repository.as_mut(), id, &title);
                let _ = answer.send(renamed.map_err(error_code));
            }
            Request::DeleteConversation { id, answer } => {
                let deleted =
                    use_cases::delete_conversation(self.repository.as_mut(), &mut self.queue, id);
                let _ = answer.send(deleted.map_err(error_code));
            }
            Request::SendMessage { id, text, waiter } => use_cases::submit_message(
                &mut self.queue,
                self.repository.as_mut(),
                self.clock.as_ref(),
                id,
                &text,
                waiter,
            ),
            Request::StopGeneration { id, answer } => {
                self.queue.cancel(id);
                let _ = answer.send(Ok(()));
            }
            Request::ShutDown { done } => {
                self.queue.cancel_all();
                self.closing = Some(done);
            }
            Request::ReplyWritten(reply) => use_cases::finish_reply(
                &mut self.queue,
                self.repository.as_mut(),
                self.clock.as_ref(),
                reply,
            ),
            // `run` stops before handing it over.
            Request::EngineStopped => {}
        }
    }

    fn import_model(&mut self, path: &Path) -> Result<LocalModelView, ErrorCode> {
        let model = use_cases::import_local_file(self.library.as_mut(), self.clock.as_ref(), path)
            .map_err(error_code)?;
        Ok(LocalModelView::from(&model))
    }

    /// Hands the model of the library at `path` to the engine, unless there
    /// is none or the queue refuses a load now.
    fn load_model(&mut self, path: &Path, answer: Answer<()>) {
        match self.model_to_load(path) {
            Ok(model) => self.to_engine(EngineJob::Load { model, answer }),
            Err(refused) => {
                let _ = answer.send(Err(error_code(refused)));
            }
        }
    }

    /// The model of the library at `path`, once the queue has let a load
    /// begin. The model is looked up first, so that a path not in the
    /// library leaves the queue as it was.
    fn model_to_load(&mut self, path: &Path) -> Result<LocalModel, ApplicationError> {
        let model = use_cases::find_local_model(self.library.as_ref(), path)?;
        self.queue.begin_model_load()?;
        Ok(model)
    }

    /// Hands the next reply to the engine, when it is free and one waits.
    fn start_next_reply(&mut self) {
        let next = use_cases::start_next_reply(
            &mut self.queue,
            self.repository.as_ref(),
            GenerationParams::default(),
        );
        if let Some(job) = next {
            self.to_engine(EngineJob::Write(job));
        }
    }

    fn to_engine(&self, job: EngineJob) {
        // Fails only when the engine thread has stopped. It reported it
        // first, so `run` stops at that report, dropping the job's waiter
        // meanwhile: it hears that the engine stopped.
        let _ = self.engine.send(job);
    }

    fn create_conversation(&mut self) -> Result<ConversationView, ErrorCode> {
        let conversation = use_cases::create_conversation(
            self.repository.as_mut(),
            self.clock.as_ref(),
            self.ids.as_mut(),
        )
        .map_err(error_code)?;
        Ok(ConversationView::new(
            &conversation,
            self.queue.state(conversation.id()),
        ))
    }

    fn list_conversations(&self) -> Result<Vec<ConversationSummaryView>, ErrorCode> {
        let summaries =
            use_cases::list_conversations(self.repository.as_ref()).map_err(error_code)?;
        Ok(summaries
            .iter()
            .map(|summary| ConversationSummaryView::new(summary, self.queue.state(summary.id)))
            .collect())
    }

    fn open_conversation(&self, id: ConversationId) -> Result<ConversationView, ErrorCode> {
        let conversation =
            use_cases::open_conversation(self.repository.as_ref(), id).map_err(error_code)?;
        Ok(ConversationView::new(&conversation, self.queue.state(id)))
    }
}

/// The engine thread: does each job in turn and reports its end to the
/// coordinator. A panic leaves the engine in an unknown state, so the
/// thread reports that it stopped, and stops.
fn run_engine(
    mut engine: Box<dyn InferenceEngine + Send>,
    jobs: Receiver<EngineJob>,
    coordinator: Sender<Request>,
) {
    for job in jobs {
        // `catch_unwind` turns a panic in the job into an `Err`, so this
        // thread can say it stopped instead of vanishing. `AssertUnwindSafe`
        // vouches that nothing half-changed is used afterwards: the engine
        // is dropped on the spot.
        let report = panic::catch_unwind(AssertUnwindSafe(|| do_job(engine.as_mut(), job)))
            .unwrap_or_else(|_| {
                tracing::error!("the inference engine panicked; it has stopped");
                Request::EngineStopped
            });
        let stopped = matches!(report, Request::EngineStopped);
        if coordinator.send(report).is_err() || stopped {
            return;
        }
    }
}

fn do_job(engine: &mut dyn InferenceEngine, job: EngineJob) -> Request {
    match job {
        EngineJob::Load { model, answer } => Request::ModelLoaded {
            outcome: use_cases::load_model(engine, &model),
            answer,
        },
        EngineJob::Write(job) => Request::ReplyWritten(use_cases::write_reply(engine, job)),
    }
}

/// The code of a failed use case. A failure of the engine or of the
/// storage carries details that the code drops, so they are written to the
/// log first.
fn error_code(error: ApplicationError) -> ErrorCode {
    match &error {
        ApplicationError::Inference(InferenceError::EngineFailure(details)) => {
            tracing::error!("inference engine failure: {details}");
        }
        ApplicationError::Repository(RepositoryError::StorageFailure(details)) => {
            tracing::error!("conversation storage failure: {details}");
        }
        ApplicationError::Library(LibraryError::Storage(details)) => {
            tracing::error!("model library failure: {details}");
        }
        _ => {}
    }
    error.into()
}

#[cfg(test)]
mod tests {
    use std::ops::ControlFlow;
    use std::sync::mpsc::{Receiver, RecvTimeoutError};
    use std::thread;
    use std::time::Duration;

    use libria_application::fakes::{
        FakeClock, FakeConversationRepository, FakeEngine, FakeIdGenerator, FakeModelLibrary,
    };
    use libria_application::ports::ModelLibrary;
    use libria_application::queue::GenerationState;
    use libria_domain::{GenerationParams, Message, ModelDescriptor, Timestamp};
    use libria_store::{SqliteConversationRepository, SqliteModelLibrary};
    use tempfile::TempDir;
    use uuid::Uuid;

    use super::*;
    use crate::logging::capture::log_of;
    use crate::views::parse_id;
    use crate::{GenerationStateView, MessageView, RoleView};

    /// How long a test waits for a request that should be answered at once.
    const TIME_LIMIT: Duration = Duration::from_secs(5);

    fn some_model_path() -> PathBuf {
        PathBuf::from("/models/tiny.gguf")
    }

    /// A GGUF file on the fake disk, not imported yet.
    fn file_to_import() -> PathBuf {
        PathBuf::from("/home/me/Downloads/llama.gguf")
    }

    /// A file on the fake disk that is no model.
    fn not_a_model() -> PathBuf {
        PathBuf::from("/home/me/Downloads/notes.txt")
    }

    /// A library holding the model at [`some_model_path`], with
    /// [`file_to_import`] and [`not_a_model`] on its disk.
    fn library() -> FakeModelLibrary {
        let mut library = FakeModelLibrary::default()
            .with_gguf_file(file_to_import(), 64)
            .with_file(not_a_model(), b"Remember the milk.");
        let model =
            LocalModel::imported(some_model_path(), 64, Timestamp::from_unix_millis(0)).unwrap();
        library.add(&model).unwrap();
        library
    }

    /// A worker driving `engine` and `repository`, with fake time and ids,
    /// and the end where the test reads the state changes it pushes.
    fn spawn_with(
        engine: impl InferenceEngine + Send + 'static,
        repository: FakeConversationRepository,
    ) -> (ChatWorker, Receiver<StateChange>) {
        let (sender, states) = mpsc::channel();
        let worker = ChatWorker::spawn(
            engine,
            repository,
            library(),
            FakeClock::default(),
            FakeIdGenerator::default(),
            move |change| {
                // The test may have stopped listening; that is its choice.
                let _ = sender.send(change);
            },
        )
        .unwrap();
        (worker, states)
    }

    fn worker_with(engine: FakeEngine, repository: FakeConversationRepository) -> ChatWorker {
        spawn_with(engine, repository).0
    }

    /// A worker whose engine replies with `chunks`, but only once a model
    /// is loaded, as a real engine does.
    fn worker_replying(chunks: &[&str]) -> ChatWorker {
        let engine = FakeEngine::replying(chunks).requiring_a_loaded_model();
        worker_with(engine, FakeConversationRepository::default())
    }

    fn loaded_worker_replying(chunks: &[&str]) -> ChatWorker {
        let worker = worker_replying(chunks);
        worker.load_model(some_model_path()).unwrap();
        worker
    }

    /// A loaded worker whose engine repeats each message, one word per
    /// chunk, and the end where the test reads its state changes.
    fn loaded_echoing_worker() -> (ChatWorker, Receiver<StateChange>) {
        let (worker, states) =
            spawn_with(FakeEngine::echoing(), FakeConversationRepository::default());
        worker.load_model(some_model_path()).unwrap();
        (worker, states)
    }

    fn new_conversation(worker: &ChatWorker) -> ConversationId {
        parse_id(&worker.create_conversation().unwrap().id).unwrap()
    }

    /// A chunk sink that hands every chunk over to the test, and the end
    /// where the test reads them.
    fn collecting_sink() -> (impl FnMut(&str) + Send + 'static, Receiver<String>) {
        let (sender, received) = mpsc::channel();
        let sink = move |chunk: &str| sender.send(chunk.to_owned()).unwrap();
        (sink, received)
    }

    fn ignore_chunks(_chunk: &str) {}

    fn message(role: RoleView, text: &str, interrupted: bool) -> MessageView {
        MessageView {
            role,
            text: text.to_owned(),
            interrupted,
        }
    }

    fn texts(worker: &ChatWorker, id: ConversationId) -> Vec<String> {
        let conversation = worker.open_conversation(id).unwrap();
        conversation
            .messages
            .into_iter()
            .map(|message| message.text)
            .collect()
    }

    fn change(conversation: ConversationId, state: GenerationState) -> StateChange {
        StateChange {
            conversation,
            state,
        }
    }

    /// Runs `request` on a thread of its own and waits for its result, at
    /// most [`TIME_LIMIT`]: a request that should be answered at once makes
    /// the test fail instead of hanging when it is not.
    fn within_time_limit<T: Send + 'static>(
        request: impl FnOnce() -> T + Send + 'static,
    ) -> Result<T, RecvTimeoutError> {
        let (done, result) = mpsc::channel();
        thread::spawn(move || done.send(request()));
        result.recv_timeout(TIME_LIMIT)
    }

    /// Makes `request` through a clone of `worker` while the model writes
    /// a reply in `conversation` (the chunk sink runs then), and returns
    /// its result.
    fn during_a_reply<T: Send + 'static>(
        worker: &ChatWorker,
        conversation: ConversationId,
        request: impl FnOnce(&ChatWorker) -> T + Send + 'static,
    ) -> Result<T, RecvTimeoutError> {
        let second = worker.clone();
        let mut request = Some(request);
        let (sender, outcome) = mpsc::channel();
        let sink = move |_: &str| {
            if let Some(request) = request.take() {
                let second = second.clone();
                sender
                    .send(within_time_limit(move || request(&second)))
                    .unwrap();
            }
        };
        worker
            .send_message(conversation, "Hello".to_owned(), sink)
            .unwrap();
        outcome.recv().unwrap()
    }

    /// Waits until `expected` is among the state changes, at most
    /// [`TIME_LIMIT`].
    fn wait_for(states: &Receiver<StateChange>, expected: StateChange) {
        loop {
            match states.recv_timeout(TIME_LIMIT) {
                Ok(seen) if seen == expected => return,
                Ok(_) => {}
                Err(error) => panic!("{expected:?} never came: {error}"),
            }
        }
    }

    #[test]
    fn loading_a_model_then_sending_a_message_streams_the_reply_in_order() {
        let worker = worker_replying(&["Hel", "lo", "!"]);
        let conversation = new_conversation(&worker);
        let (sink, chunks) = collecting_sink();

        assert_eq!(worker.load_model(some_model_path()), Ok(()));
        assert_eq!(
            worker.send_message(conversation, "Hi".to_owned(), sink),
            Ok(())
        );

        assert_eq!(chunks.try_iter().collect::<Vec<_>>(), ["Hel", "lo", "!"]);
    }

    #[test]
    fn an_opened_conversation_holds_the_message_and_the_finished_reply() {
        let worker = loaded_worker_replying(&["Hel", "lo", "!"]);
        let conversation = new_conversation(&worker);

        worker
            .send_message(conversation, "Hi".to_owned(), ignore_chunks)
            .unwrap();

        let opened = worker.open_conversation(conversation).unwrap();
        assert_eq!(
            opened.messages,
            [
                message(RoleView::User, "Hi", false),
                message(RoleView::Assistant, "Hello!", false),
            ]
        );
        assert_eq!(opened.title.as_deref(), Some("Hi"));
        assert_eq!(opened.state, GenerationStateView::Idle);
    }

    #[test]
    fn a_new_conversation_is_empty_idle_and_listed() {
        let worker = worker_replying(&["Hi"]);

        let created = worker.create_conversation().unwrap();

        assert!(created.messages.is_empty());
        assert_eq!(created.title, None);
        assert_eq!(created.state, GenerationStateView::Idle);
        let listed: Vec<_> = worker
            .list_conversations()
            .unwrap()
            .into_iter()
            .map(|summary| summary.id)
            .collect();
        assert_eq!(listed, [created.id]);
    }

    #[test]
    fn each_message_goes_to_the_conversation_it_names() {
        let worker = loaded_worker_replying(&["Hi"]);
        let [first, second] = [(); 2].map(|()| new_conversation(&worker));

        for (id, text) in [(first, "Hello"), (second, "Bonjour"), (first, "Again")] {
            worker
                .send_message(id, text.to_owned(), ignore_chunks)
                .unwrap();
        }

        assert_eq!(texts(&worker, first), ["Hello", "Hi", "Again", "Hi"]);
        assert_eq!(texts(&worker, second), ["Bonjour", "Hi"]);
    }

    #[test]
    fn a_renamed_conversation_is_listed_under_its_new_title() {
        let worker = worker_replying(&["Hi"]);
        let conversation = new_conversation(&worker);

        worker
            .rename_conversation(conversation, "Trip to Lyon".to_owned())
            .unwrap();

        let listed = worker.list_conversations().unwrap();
        assert_eq!(listed[0].title.as_deref(), Some("Trip to Lyon"));
    }

    #[test]
    fn a_blank_title_is_refused_with_its_own_code() {
        let worker = worker_replying(&["Hi"]);
        let conversation = new_conversation(&worker);

        assert_eq!(
            worker.rename_conversation(conversation, "  ".to_owned()),
            Err(ErrorCode::EmptyTitle)
        );
    }

    #[test]
    fn a_deleted_conversation_is_gone() {
        let worker = worker_replying(&["Hi"]);
        let conversation = new_conversation(&worker);

        worker.delete_conversation(conversation).unwrap();

        assert_eq!(
            worker.open_conversation(conversation),
            Err(ErrorCode::ConversationNotFound)
        );
        assert_eq!(worker.list_conversations(), Ok(vec![]));
    }

    #[test]
    fn a_conversation_that_does_not_exist_is_not_found() {
        let worker = loaded_worker_replying(&["Hi"]);
        let unknown = ConversationId::from_uuid(Uuid::from_u128(42));
        let not_found = Err(ErrorCode::ConversationNotFound);

        assert_eq!(worker.open_conversation(unknown).map(|_| ()), not_found);
        assert_eq!(
            worker.rename_conversation(unknown, "Title".to_owned()),
            not_found
        );
        assert_eq!(worker.delete_conversation(unknown), not_found);
        assert_eq!(
            worker.send_message(unknown, "Hello".to_owned(), ignore_chunks),
            not_found
        );
    }

    #[test]
    fn a_message_that_cannot_be_stored_reports_a_storage_failure() {
        let mut repository = FakeConversationRepository::default();
        // The conversation is created, then the disk is full.
        repository.fail_saves_after(1, RepositoryError::StorageFailure("disk full".to_owned()));
        let worker = worker_with(FakeEngine::replying(&["Hi"]), repository);
        let conversation = new_conversation(&worker);

        let result = worker.send_message(conversation, "Hello".to_owned(), ignore_chunks);

        assert_eq!(result, Err(ErrorCode::StorageFailure));
    }

    #[test]
    fn stopping_during_a_reply_interrupts_it_and_keeps_the_text_so_far() {
        let worker = loaded_worker_replying(&["Once", " upon", " a time"]);
        let conversation = new_conversation(&worker);
        let stopper = worker.clone();
        let (sender, chunks) = mpsc::channel();

        // The user presses stop as soon as the first chunk shows up.
        let result = worker.send_message(
            conversation,
            "Tell me a story".to_owned(),
            move |chunk: &str| {
                sender.send(chunk.to_owned()).unwrap();
                stopper.stop_generation(conversation).unwrap();
            },
        );

        assert_eq!(result, Ok(()));
        assert_eq!(chunks.try_iter().collect::<Vec<_>>(), ["Once"]);
        let opened = worker.open_conversation(conversation).unwrap();
        assert_eq!(
            opened.messages.last(),
            Some(&message(RoleView::Assistant, "Once", true))
        );
    }

    #[test]
    fn a_stop_asked_for_between_replies_does_not_cancel_the_next_one() {
        let worker = loaded_worker_replying(&["Hi", "!"]);
        let conversation = new_conversation(&worker);
        let (sink, chunks) = collecting_sink();

        worker.stop_generation(conversation).unwrap();
        worker
            .send_message(conversation, "Hello".to_owned(), sink)
            .unwrap();

        assert_eq!(chunks.try_iter().collect::<Vec<_>>(), ["Hi", "!"]);
    }

    #[test]
    fn sending_before_any_model_is_loaded_returns_no_model_loaded() {
        let worker = worker_replying(&["Hi"]);
        let conversation = new_conversation(&worker);
        let (sink, chunks) = collecting_sink();

        let result = worker.send_message(conversation, "Hello".to_owned(), sink);

        assert_eq!(result, Err(ErrorCode::NoModelLoaded));
        assert_eq!(chunks.try_iter().count(), 0);
    }

    #[test]
    fn a_second_message_while_the_conversation_waits_for_its_reply_is_busy() {
        let worker = loaded_worker_replying(&["Hi"]);
        let conversation = new_conversation(&worker);

        let result = during_a_reply(&worker, conversation, move |worker| {
            worker.send_message(conversation, "Again".to_owned(), ignore_chunks)
        });

        assert_eq!(result, Ok(Err(ErrorCode::Busy)));
    }

    #[test]
    fn the_worker_answers_other_requests_while_a_reply_is_written() {
        let worker = loaded_worker_replying(&["Hi"]);
        let [writing, other] = [(); 2].map(|()| new_conversation(&worker));

        let result = during_a_reply(&worker, writing, move |worker| {
            (
                worker.list_conversations().map(|list| list.len()),
                worker.open_conversation(writing).map(|view| view.state),
                worker.rename_conversation(other, "Renamed".to_owned()),
                worker.create_conversation().map(|_| ()),
            )
        });

        assert_eq!(
            result,
            Ok((Ok(2), Ok(GenerationStateView::Generating), Ok(()), Ok(())))
        );
    }

    #[test]
    fn loading_a_model_during_a_reply_is_refused_as_model_in_use() {
        let worker = loaded_worker_replying(&["Hi"]);
        let conversation = new_conversation(&worker);

        let result = during_a_reply(&worker, conversation, |worker| {
            worker.load_model(some_model_path())
        });

        assert_eq!(result, Ok(Err(ErrorCode::ModelInUse)));
    }

    /// Has the model reply in `first`. As soon as its first chunk shows up,
    /// the user writes in `second`: `second_request` runs on a thread of
    /// its own, and once that request is queued, `once_queued` runs while
    /// the first reply is still being written. Returns what the first
    /// reply's sink heard, and the end where the second request's outcome
    /// arrives.
    fn while_a_reply_is_written_in(
        worker: &ChatWorker,
        states: Receiver<StateChange>,
        [first, second]: [ConversationId; 2],
        second_request: impl FnOnce() -> Result<(), ErrorCode> + Send + 'static,
        once_queued: impl FnOnce() + Send + 'static,
    ) -> (Vec<String>, Receiver<Result<(), ErrorCode>>) {
        let (mut first_sink, first_chunks) = collecting_sink();
        let mut pending = Some((second_request, once_queued));
        let (outcome_sender, second_outcome) = mpsc::channel();
        let sink = move |chunk: &str| {
            first_sink(chunk);
            if let Some((second_request, once_queued)) = pending.take() {
                let outcome_sender = outcome_sender.clone();
                thread::spawn(move || outcome_sender.send(second_request()));
                wait_for(&states, change(second, GenerationState::Queued));
                once_queued();
            }
        };
        worker
            .send_message(first, "Hello from one".to_owned(), sink)
            .unwrap();
        (first_chunks.try_iter().collect(), second_outcome)
    }

    #[test]
    fn a_message_in_another_conversation_waits_its_turn_and_gets_its_own_reply() {
        let (worker, states) = loaded_echoing_worker();
        let conversations = [(); 2].map(|()| new_conversation(&worker));
        let second = conversations[1];
        let (second_sink, second_chunks) = collecting_sink();
        let second_worker = worker.clone();

        let (first_chunks, second_outcome) = while_a_reply_is_written_in(
            &worker,
            states,
            conversations,
            move || second_worker.send_message(second, "Hello from two".to_owned(), second_sink),
            || {},
        );

        assert_eq!(second_outcome.recv_timeout(TIME_LIMIT), Ok(Ok(())));
        assert_eq!(first_chunks, ["Hello ", "from ", "one"]);
        assert_eq!(
            second_chunks.try_iter().collect::<Vec<_>>(),
            ["Hello ", "from ", "two"]
        );
        assert_eq!(texts(&worker, second), ["Hello from two", "Hello from two"]);
    }

    #[test]
    fn stopping_a_message_that_waits_withdraws_it_and_spares_the_reply_in_progress() {
        let (worker, states) = loaded_echoing_worker();
        let conversations = [(); 2].map(|()| new_conversation(&worker));
        let second = conversations[1];
        let (second_sink, second_chunks) = collecting_sink();
        let second_worker = worker.clone();
        let stopper = worker.clone();

        let (first_chunks, second_outcome) = while_a_reply_is_written_in(
            &worker,
            states,
            conversations,
            move || second_worker.send_message(second, "Hello from two".to_owned(), second_sink),
            move || stopper.stop_generation(second).unwrap(),
        );

        assert_eq!(second_outcome.recv_timeout(TIME_LIMIT), Ok(Ok(())));
        assert_eq!(second_chunks.try_iter().count(), 0);
        assert_eq!(first_chunks, ["Hello ", "from ", "one"]);
        // The message stays, without a reply.
        assert_eq!(texts(&worker, second), ["Hello from two"]);
    }

    #[test]
    fn every_change_of_state_is_pushed() {
        let (worker, states) = spawn_with(
            FakeEngine::replying(&["Hi"]),
            FakeConversationRepository::default(),
        );
        let conversation = new_conversation(&worker);

        worker
            .send_message(conversation, "Hello".to_owned(), ignore_chunks)
            .unwrap();
        // Requests are handled in order: once a later one is answered, the
        // changes of the reply have been pushed.
        worker.list_conversations().unwrap();

        assert_eq!(
            states.try_iter().collect::<Vec<_>>(),
            [
                change(conversation, GenerationState::Queued),
                change(conversation, GenerationState::Generating),
                change(conversation, GenerationState::Idle),
            ]
        );
    }

    #[test]
    fn deleting_the_conversation_being_answered_stops_its_reply() {
        let worker = loaded_worker_replying(&["Once", " upon", " a time"]);
        let conversation = new_conversation(&worker);
        let deleter = worker.clone();
        let (sender, chunks) = mpsc::channel();

        let result = worker.send_message(
            conversation,
            "Tell me a story".to_owned(),
            move |chunk: &str| {
                sender.send(chunk.to_owned()).unwrap();
                deleter.delete_conversation(conversation).unwrap();
            },
        );

        assert_eq!(result, Ok(()));
        assert_eq!(chunks.try_iter().collect::<Vec<_>>(), ["Once"]);
        assert_eq!(
            worker.open_conversation(conversation).map(|_| ()),
            Err(ErrorCode::ConversationNotFound)
        );
    }

    #[test]
    fn after_a_failed_request_the_next_one_is_accepted() {
        let worker = worker_replying(&["Hi"]);
        let conversation = new_conversation(&worker);

        let refused = worker.send_message(conversation, "Hello".to_owned(), ignore_chunks);
        worker.load_model(some_model_path()).unwrap();
        let accepted = worker.send_message(conversation, "Hello".to_owned(), ignore_chunks);

        assert_eq!(refused, Err(ErrorCode::NoModelLoaded));
        assert_eq!(accepted, Ok(()));
    }

    #[test]
    fn a_model_the_engine_cannot_load_returns_the_engine_s_reason() {
        let engine = FakeEngine::failing_to_load(InferenceError::ModelNotFound);
        let worker = worker_with(engine, FakeConversationRepository::default());

        assert_eq!(
            worker.load_model(some_model_path()),
            Err(ErrorCode::ModelNotFound)
        );
        // The failed load does not leave the worker loading.
        assert_eq!(
            worker.load_model(some_model_path()),
            Err(ErrorCode::ModelNotFound)
        );
    }

    #[test]
    fn a_model_that_is_not_in_the_library_is_refused_before_the_engine() {
        let worker = worker_replying(&["Hi"]);

        assert_eq!(
            worker.load_model(file_to_import()),
            Err(ErrorCode::ModelNotInLibrary)
        );
        // Not left loading: the model of the library still loads.
        assert_eq!(worker.load_model(some_model_path()), Ok(()));
    }

    #[test]
    fn an_imported_file_is_given_with_its_path_and_name_and_can_then_be_loaded() {
        let worker = worker_replying(&["Hel", "lo"]);
        let conversation = new_conversation(&worker);

        let imported = worker.import_model(file_to_import()).unwrap();

        assert_eq!(
            imported,
            LocalModelView {
                path: "/home/me/Downloads/llama.gguf".to_owned(),
                name: "llama.gguf".to_owned(),
            }
        );
        assert_eq!(worker.load_model(file_to_import()), Ok(()));
        assert_eq!(
            worker.send_message(conversation, "Hi".to_owned(), ignore_chunks),
            Ok(())
        );
    }

    #[test]
    fn importing_a_file_that_is_not_gguf_is_refused_as_unsupported() {
        let worker = worker_replying(&["Hi"]);

        assert_eq!(
            worker.import_model(not_a_model()),
            Err(ErrorCode::UnsupportedFormat)
        );
        assert_eq!(
            worker.load_model(not_a_model()),
            Err(ErrorCode::ModelNotInLibrary)
        );
    }

    #[test]
    fn importing_a_file_that_does_not_exist_is_not_found() {
        let worker = worker_replying(&["Hi"]);

        assert_eq!(
            worker.import_model(PathBuf::from("/home/me/gone.gguf")),
            Err(ErrorCode::ModelNotFound)
        );
    }

    #[test]
    fn the_worker_imports_while_a_reply_is_written() {
        let worker = loaded_worker_replying(&["Hel", "lo", "!"]);
        let conversation = new_conversation(&worker);

        let imported = during_a_reply(&worker, conversation, |second| {
            second.import_model(file_to_import())
        });

        assert!(matches!(imported, Ok(Ok(_))), "{imported:?}");
    }

    #[test]
    fn the_details_of_an_engine_failure_are_logged_and_the_code_is_returned() {
        let failure = InferenceError::EngineFailure("out of memory".to_owned());
        let mut code = None;

        let log = log_of(|| code = Some(error_code(failure.into())));

        assert_eq!(code, Some(ErrorCode::EngineFailure));
        assert!(log.contains("out of memory"), "log: {log:?}");
    }

    #[test]
    fn the_details_of_a_storage_failure_are_logged_and_the_code_is_returned() {
        let failure = RepositoryError::StorageFailure("disk full".to_owned());
        let mut code = None;

        let log = log_of(|| code = Some(error_code(failure.into())));

        assert_eq!(code, Some(ErrorCode::StorageFailure));
        assert!(log.contains("disk full"), "log: {log:?}");
    }

    #[test]
    fn the_details_of_a_library_failure_are_logged_and_the_code_is_returned() {
        let failure = LibraryError::Storage("database is locked".to_owned());
        let mut code = None;

        let log = log_of(|| code = Some(error_code(failure.into())));

        assert_eq!(code, Some(ErrorCode::LibraryFailure));
        assert!(log.contains("database is locked"), "log: {log:?}");
    }

    #[test]
    fn when_the_worker_thread_is_gone_every_request_says_so() {
        let (requests, inbox) = mpsc::channel();
        drop(inbox);
        let worker = ChatWorker { requests };
        let id = ConversationId::from_uuid(Uuid::from_u128(1));
        let stopped = Err(ErrorCode::EngineStopped);

        assert_eq!(worker.load_model(some_model_path()), stopped);
        assert_eq!(worker.import_model(file_to_import()).map(|_| ()), stopped);
        assert_eq!(worker.create_conversation().map(|_| ()), stopped);
        assert_eq!(worker.list_conversations().map(|_| ()), stopped);
        assert_eq!(worker.open_conversation(id).map(|_| ()), stopped);
        assert_eq!(worker.rename_conversation(id, "Title".to_owned()), stopped);
        assert_eq!(worker.delete_conversation(id), stopped);
        assert_eq!(
            worker.send_message(id, "Hello".to_owned(), ignore_chunks),
            stopped
        );
        assert_eq!(worker.stop_generation(id), stopped);
    }

    /// An engine with a bug: it panics as soon as it is asked to reply.
    struct PanickingEngine;

    impl InferenceEngine for PanickingEngine {
        fn load_model(&mut self, _model: &ModelDescriptor) -> Result<(), InferenceError> {
            Ok(())
        }

        fn loaded_model(&self) -> Option<&ModelDescriptor> {
            None
        }

        fn generate(
            &mut self,
            _messages: &[Message],
            _params: GenerationParams,
            _on_chunk: &mut dyn FnMut(&str) -> ControlFlow<()>,
        ) -> Result<(), InferenceError> {
            panic!("a bug in the engine")
        }
    }

    #[test]
    fn once_the_engine_thread_has_panicked_every_request_says_the_engine_stopped() {
        let (worker, _states) = spawn_with(PanickingEngine, FakeConversationRepository::default());
        let conversation = new_conversation(&worker);
        let sender = worker.clone();
        let next = worker.clone();

        let first = within_time_limit(move || {
            sender.send_message(conversation, "Hello".to_owned(), ignore_chunks)
        });
        let second = within_time_limit(move || {
            next.send_message(conversation, "Hello".to_owned(), ignore_chunks)
        });

        assert_eq!(first, Ok(Err(ErrorCode::EngineStopped)));
        assert_eq!(second, Ok(Err(ErrorCode::EngineStopped)));
    }

    /// An engine whose replies never end on their own: it writes "word "
    /// again and again until it is stopped.
    struct EndlessEngine;

    impl InferenceEngine for EndlessEngine {
        fn load_model(&mut self, _model: &ModelDescriptor) -> Result<(), InferenceError> {
            Ok(())
        }

        fn loaded_model(&self) -> Option<&ModelDescriptor> {
            None
        }

        fn generate(
            &mut self,
            _messages: &[Message],
            _params: GenerationParams,
            on_chunk: &mut dyn FnMut(&str) -> ControlFlow<()>,
        ) -> Result<(), InferenceError> {
            while on_chunk("word ").is_continue() {
                thread::sleep(Duration::from_millis(1));
            }
            Ok(())
        }
    }

    /// An engine that is still reading the conversation, as llama.cpp does
    /// before the first word of a long one: it says when it starts reading,
    /// cannot be stopped, and writes nothing until the test lets it go, or
    /// [`TIME_LIMIT`] passes.
    struct ReadingEngine {
        reading: Sender<()>,
        release: Receiver<()>,
    }

    impl InferenceEngine for ReadingEngine {
        fn load_model(&mut self, _model: &ModelDescriptor) -> Result<(), InferenceError> {
            Ok(())
        }

        fn loaded_model(&self) -> Option<&ModelDescriptor> {
            None
        }

        fn generate(
            &mut self,
            _messages: &[Message],
            _params: GenerationParams,
            _on_chunk: &mut dyn FnMut(&str) -> ControlFlow<()>,
        ) -> Result<(), InferenceError> {
            let _ = self.reading.send(());
            let _ = self.release.recv_timeout(TIME_LIMIT);
            Ok(())
        }
    }

    /// A worker driving `engine` and keeping its conversations and its
    /// library in the SQLite file at `path`, as the app does.
    fn worker_on_file(engine: impl InferenceEngine + Send + 'static, path: &Path) -> ChatWorker {
        ChatWorker::spawn(
            engine,
            SqliteConversationRepository::open(path).unwrap(),
            SqliteModelLibrary::open(path).unwrap(),
            FakeClock::default(),
            FakeIdGenerator::default(),
            |_| {},
        )
        .unwrap()
    }

    /// Sends a message in `conversation` from a thread of its own, and
    /// returns once the model has written the first piece of its reply,
    /// with the thread that gives the request's outcome.
    fn reply_started(
        worker: &ChatWorker,
        conversation: ConversationId,
    ) -> thread::JoinHandle<Result<(), ErrorCode>> {
        let (started, has_started) = mpsc::channel();
        let sender = worker.clone();
        let request = thread::spawn(move || {
            sender.send_message(conversation, "Tell me a story".to_owned(), move |_| {
                // The test stops listening after the first piece.
                let _ = started.send(());
            })
        });
        has_started.recv_timeout(TIME_LIMIT).unwrap();
        request
    }

    #[test]
    fn shutting_down_during_a_reply_keeps_it_as_interrupted() {
        let folder = TempDir::new().unwrap();
        let path = folder.path().join("libria.db");
        let worker = worker_on_file(EndlessEngine, &path);
        let conversation = new_conversation(&worker);
        let request = reply_started(&worker, conversation);

        let outcome = worker.shut_down(TIME_LIMIT);

        assert_eq!(outcome, Shutdown::Complete);
        assert_eq!(request.join().unwrap(), Ok(()));
        let stored = SqliteConversationRepository::open(&path)
            .unwrap()
            .load(conversation)
            .unwrap();
        let reply = stored.messages().last().unwrap();
        assert!(reply.is_interrupted());
        assert!(reply.text().starts_with("word "), "{:?}", reply.text());
    }

    #[test]
    fn shutting_down_closes_the_database_file() {
        let folder = TempDir::new().unwrap();
        let path = folder.path().join("libria.db");
        let write_ahead_log = folder.path().join("libria.db-wal");
        let worker = worker_on_file(EndlessEngine, &path);
        new_conversation(&worker);
        assert!(write_ahead_log.exists());

        let outcome = worker.shut_down(TIME_LIMIT);

        // SQLite writes the log back into the file and deletes it when the
        // last connection closes: the file is then complete on its own.
        assert_eq!(outcome, Shutdown::Complete);
        assert!(!write_ahead_log.exists());
    }

    #[test]
    fn shutting_down_withdraws_the_replies_that_wait() {
        let (worker, states) = spawn_with(EndlessEngine, FakeConversationRepository::default());
        let written = new_conversation(&worker);
        let waiting = new_conversation(&worker);
        let _request = reply_started(&worker, written);
        let sender = worker.clone();
        let waiting_request =
            thread::spawn(move || sender.send_message(waiting, "Hello".to_owned(), ignore_chunks));
        wait_for(&states, change(waiting, GenerationState::Queued));

        let outcome = worker.shut_down(TIME_LIMIT);

        assert_eq!(outcome, Shutdown::Complete);
        assert_eq!(waiting_request.join().unwrap(), Ok(()));
    }

    #[test]
    fn a_reply_that_cannot_stop_in_time_lets_the_shutdown_give_up() {
        let (reading, is_reading) = mpsc::channel();
        let (release, held) = mpsc::channel();
        let engine = ReadingEngine {
            reading,
            release: held,
        };
        let (worker, _states) = spawn_with(engine, FakeConversationRepository::default());
        let conversation = new_conversation(&worker);
        let sender = worker.clone();
        thread::spawn(move || sender.send_message(conversation, "Hello".to_owned(), ignore_chunks));
        // Not the `generating` state: the engine may not have begun yet,
        // and a reply stopped before it begins ends at once.
        is_reading.recv_timeout(TIME_LIMIT).unwrap();

        let outcome = worker.shut_down(Duration::from_millis(50));

        assert_eq!(outcome, Shutdown::TimedOut);
        drop(release);
    }

    #[test]
    fn once_shut_down_every_request_says_the_engine_stopped() {
        let worker = worker_replying(&["Hi"]);

        worker.shut_down(TIME_LIMIT);

        assert_eq!(
            worker.list_conversations().map(|_| ()),
            Err(ErrorCode::EngineStopped)
        );
    }
}
