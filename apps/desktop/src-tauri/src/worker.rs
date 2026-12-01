use std::io;
use std::ops::ControlFlow;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;

use libria_application::ApplicationError;
use libria_application::ports::{
    Clock, ConversationRepository, IdGenerator, InferenceEngine, InferenceError, RepositoryError,
};
use libria_application::use_cases;
use libria_domain::{ConversationId, GenerationParams, ModelDescriptor, ModelFormat};

use crate::{ConversationView, ErrorCode};

/// A handle to the thread that owns the inference engine and the
/// conversations, so that the slow work (loading a model, writing a reply)
/// never runs on the thread that draws the window.
///
/// Every method waits for the worker's answer, except
/// [`ChatWorker::stop_generation`], so call them from a thread that may
/// block. The worker does one long job at a time, loading a model or
/// writing a reply: a second one is refused with [`ErrorCode::Busy`]
/// rather than queued. Clones are cheap and all talk to the same worker;
/// its thread ends when the last clone is dropped.
#[derive(Clone)]
pub struct ChatWorker {
    /// Where requests are posted; the worker handles them in order.
    requests: Sender<Request>,
    /// Set while a long job runs, so that a second one is refused at once.
    busy: Arc<AtomicBool>,
    /// Set to ask the reply in progress to stop. It is a shared flag, not a
    /// request, because the worker reads no request while it is replying.
    stop: Arc<AtomicBool>,
}

/// Receives each piece of the reply as soon as it is written.
type ChunkSink = Box<dyn FnMut(&str) + Send>;

/// What a handle asks of the worker. Each request carries the sender on
/// which the worker posts its answer.
enum Request {
    LoadModel {
        model: ModelDescriptor,
        answer: Sender<Result<(), ErrorCode>>,
    },
    SendMessage {
        text: String,
        on_chunk: ChunkSink,
        answer: Sender<Result<(), ErrorCode>>,
    },
    GetConversation {
        answer: Sender<Result<ConversationView, ErrorCode>>,
    },
}

impl ChatWorker {
    /// Starts the worker thread, which takes the engine, and the
    /// repository, clock and id generator that keep the conversations. The
    /// first message starts a conversation. Fails only when the operating
    /// system cannot start a thread.
    pub fn spawn(
        engine: impl InferenceEngine + Send + 'static,
        repository: impl ConversationRepository + Send + 'static,
        clock: impl Clock + Send + 'static,
        ids: impl IdGenerator + Send + 'static,
    ) -> io::Result<Self> {
        let (requests, inbox) = mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));
        let worker = Worker {
            engine: Box::new(engine),
            repository: Box::new(repository),
            clock: Box::new(clock),
            ids: Box::new(ids),
            open: None,
            stop: Arc::clone(&stop),
        };
        thread::Builder::new()
            .name("libria-engine".to_owned())
            .spawn(move || worker.run(inbox))?;
        Ok(Self {
            requests,
            busy: Arc::new(AtomicBool::new(false)),
            stop,
        })
    }

    /// Loads the model file at `path` in place of the current model, and
    /// returns once it is loaded.
    pub fn load_model(&self, path: PathBuf) -> Result<(), ErrorCode> {
        let model = model_at(path)?;
        self.run_job(|answer| Request::LoadModel { model, answer })
    }

    /// Appends the user's `text` to the open conversation, started first if
    /// there is none, and has the model reply, handing each piece of the
    /// reply to `on_chunk` as soon as it is written. Returns once the reply
    /// has ended: finished, stopped or failed.
    pub fn send_message(
        &self,
        text: String,
        on_chunk: impl FnMut(&str) + Send + 'static,
    ) -> Result<(), ErrorCode> {
        let on_chunk: ChunkSink = Box::new(on_chunk);
        self.run_job(|answer| Request::SendMessage {
            text,
            on_chunk,
            answer,
        })
    }

    /// Asks the reply in progress to stop after its current piece. The
    /// text written so far is kept as an interrupted reply. Does nothing
    /// when no reply is in progress, and returns at once.
    pub fn stop_generation(&self) {
        self.stop.store(true, Ordering::SeqCst);
    }

    /// The open conversation so far, empty before the first message. Asked
    /// during a long job, it is answered once that job ends.
    pub fn conversation(&self) -> Result<ConversationView, ErrorCode> {
        self.ask(|answer| Request::GetConversation { answer })?
    }

    /// Posts a long job unless one is already running, and waits for its
    /// outcome.
    fn run_job(
        &self,
        request: impl FnOnce(Sender<Result<(), ErrorCode>>) -> Request,
    ) -> Result<(), ErrorCode> {
        // `swap` sets the flag and returns its old value in one step, so two
        // callers can never both see "not busy".
        if self.busy.swap(true, Ordering::SeqCst) {
            return Err(ErrorCode::Busy);
        }
        // A stop asked for before this job must not cancel the reply it may
        // write.
        self.stop.store(false, Ordering::SeqCst);
        let outcome = self.ask(request);
        // Cleared here rather than by the worker, so that it is cleared even
        // when the worker thread has died.
        self.busy.store(false, Ordering::SeqCst);
        outcome?
    }

    /// Posts a request and waits for the worker's answer.
    fn ask<T>(&self, request: impl FnOnce(Sender<T>) -> Request) -> Result<T, ErrorCode> {
        let (answer, answered) = mpsc::channel();
        // Both steps fail only when the worker thread has ended.
        self.requests
            .send(request(answer))
            .map_err(|_| ErrorCode::EngineStopped)?;
        answered.recv().map_err(|_| ErrorCode::EngineStopped)
    }
}

/// What lives on the worker thread. Only that thread touches the engine
/// and the conversations, so they need no lock.
///
/// The ports are boxed trait objects (`Box<dyn …>`) rather than generic
/// parameters: the use cases take them as `dyn` anyway, and the struct
/// stays readable with four of them.
struct Worker {
    engine: Box<dyn InferenceEngine + Send>,
    repository: Box<dyn ConversationRepository + Send>,
    clock: Box<dyn Clock + Send>,
    ids: Box<dyn IdGenerator + Send>,
    /// The conversation the screen shows, once the first message has
    /// started it. Only its id: the repository holds the conversation.
    open: Option<ConversationId>,
    stop: Arc<AtomicBool>,
}

impl Worker {
    /// Handles requests one at a time until every handle is dropped.
    fn run(mut self, inbox: Receiver<Request>) {
        for request in inbox {
            self.handle(request);
        }
    }

    fn handle(&mut self, request: Request) {
        // Posting an answer fails only when the handle no longer waits for
        // it; there is then no one to tell, so the failure is ignored.
        match request {
            Request::LoadModel { model, answer } => {
                let _ = answer.send(self.load_model(&model));
            }
            Request::SendMessage {
                text,
                on_chunk,
                answer,
            } => {
                let _ = answer.send(self.send_message(&text, on_chunk));
            }
            Request::GetConversation { answer } => {
                let _ = answer.send(self.conversation());
            }
        }
    }

    fn load_model(&mut self, model: &ModelDescriptor) -> Result<(), ErrorCode> {
        use_cases::load_model(self.engine.as_mut(), model).map_err(error_code)
    }

    fn send_message(&mut self, text: &str, mut on_chunk: ChunkSink) -> Result<(), ErrorCode> {
        let id = self.open_conversation_id()?;
        let stop = &self.stop;
        let mut forward = |chunk: &str| {
            on_chunk(chunk);
            // Checked after forwarding, so a stopped reply keeps exactly the
            // text the user has seen.
            if stop.load(Ordering::SeqCst) {
                ControlFlow::Break(())
            } else {
                ControlFlow::Continue(())
            }
        };
        use_cases::send_message(
            self.engine.as_mut(),
            self.repository.as_mut(),
            self.clock.as_ref(),
            id,
            text,
            GenerationParams::default(),
            &mut forward,
        )
        .map_err(error_code)
    }

    /// The open conversation, empty when no message has started one.
    fn conversation(&self) -> Result<ConversationView, ErrorCode> {
        let Some(id) = self.open else {
            return Ok(ConversationView { messages: vec![] });
        };
        let conversation =
            use_cases::open_conversation(self.repository.as_ref(), id).map_err(error_code)?;
        Ok(ConversationView::from(&conversation))
    }

    /// The id of the open conversation, created now when there is none.
    // Temporary: the screen holds one conversation and has no way yet to
    // start or pick one, so the first message starts it.
    fn open_conversation_id(&mut self) -> Result<ConversationId, ErrorCode> {
        if let Some(id) = self.open {
            return Ok(id);
        }
        let conversation = use_cases::create_conversation(
            self.repository.as_mut(),
            self.clock.as_ref(),
            self.ids.as_mut(),
        )
        .map_err(error_code)?;
        self.open = Some(conversation.id());
        Ok(conversation.id())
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
        _ => {}
    }
    error.into()
}

/// Describes the model file at `path`, named after the file. Every file is
/// described as GGUF, the only format so far: the engine checks the file
/// and refuses any other format.
fn model_at(path: PathBuf) -> Result<ModelDescriptor, ErrorCode> {
    let name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    ModelDescriptor::new(name, path, ModelFormat::Gguf).map_err(ErrorCode::from)
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc::RecvTimeoutError;
    use std::time::Duration;

    use libria_application::fakes::{
        FakeClock, FakeConversationRepository, FakeEngine, FakeIdGenerator,
    };

    use super::*;
    use crate::logging::capture::log_of;
    use crate::{MessageView, RoleView};

    /// How long a test waits for a request that should be answered at once.
    const TIME_LIMIT: Duration = Duration::from_secs(5);

    fn some_model_path() -> PathBuf {
        PathBuf::from("/models/tiny.gguf")
    }

    /// A worker driving `engine` and `repository`, with fake time and ids.
    fn worker_with(engine: FakeEngine, repository: FakeConversationRepository) -> ChatWorker {
        ChatWorker::spawn(
            engine,
            repository,
            FakeClock::default(),
            FakeIdGenerator::default(),
        )
        .unwrap()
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

    /// Makes `request` through a second handle while the worker is in the
    /// middle of a reply, and returns its result. The request runs on a
    /// thread of its own with a time limit: a request that waits for the
    /// reply to end makes the test fail instead of hanging forever.
    fn during_a_reply<T: Send + 'static>(
        request: impl FnOnce(&ChatWorker) -> T + Send + 'static,
    ) -> Result<T, RecvTimeoutError> {
        let worker = loaded_worker_replying(&["Hi"]);
        let second = worker.clone();
        let mut request = Some(request);
        let (sender, outcome) = mpsc::channel();

        let sink = move |_: &str| {
            // The sink runs on the worker thread, while the reply is being written.
            if let Some(request) = request.take() {
                let second = second.clone();
                let (done, result) = mpsc::channel();
                thread::spawn(move || done.send(request(&second)));
                sender.send(result.recv_timeout(TIME_LIMIT)).unwrap();
            }
        };
        worker.send_message("Hello".to_owned(), sink).unwrap();

        outcome.recv().unwrap()
    }

    #[test]
    fn loading_a_model_then_sending_a_message_streams_the_reply_in_order() {
        let worker = worker_replying(&["Hel", "lo", "!"]);
        let (sink, chunks) = collecting_sink();

        assert_eq!(worker.load_model(some_model_path()), Ok(()));
        assert_eq!(worker.send_message("Hi".to_owned(), sink), Ok(()));

        assert_eq!(chunks.try_iter().collect::<Vec<_>>(), ["Hel", "lo", "!"]);
    }

    #[test]
    fn the_conversation_holds_the_message_and_the_finished_reply() {
        let worker = loaded_worker_replying(&["Hel", "lo", "!"]);

        worker.send_message("Hi".to_owned(), ignore_chunks).unwrap();

        assert_eq!(
            worker.conversation(),
            Ok(ConversationView {
                messages: vec![
                    message(RoleView::User, "Hi", false),
                    message(RoleView::Assistant, "Hello!", false),
                ],
            })
        );
    }

    #[test]
    fn before_any_message_the_conversation_is_empty() {
        let worker = worker_replying(&["Hi"]);

        assert_eq!(
            worker.conversation(),
            Ok(ConversationView { messages: vec![] })
        );
    }

    #[test]
    fn every_message_goes_to_the_same_conversation() {
        let worker = loaded_worker_replying(&["Hi"]);

        worker
            .send_message("Hello".to_owned(), ignore_chunks)
            .unwrap();
        worker
            .send_message("Again".to_owned(), ignore_chunks)
            .unwrap();

        assert_eq!(
            worker.conversation().unwrap().messages,
            [
                message(RoleView::User, "Hello", false),
                message(RoleView::Assistant, "Hi", false),
                message(RoleView::User, "Again", false),
                message(RoleView::Assistant, "Hi", false),
            ]
        );
    }

    #[test]
    fn a_conversation_that_cannot_be_stored_is_reported_as_internal() {
        let mut repository = FakeConversationRepository::default();
        repository.fail_saves_after(0, RepositoryError::StorageFailure("disk full".to_owned()));
        let worker = worker_with(FakeEngine::replying(&["Hi"]), repository);

        let result = worker.send_message("Hello".to_owned(), ignore_chunks);

        assert_eq!(result, Err(ErrorCode::Internal));
    }

    #[test]
    fn stopping_during_a_reply_interrupts_it_and_keeps_the_text_so_far() {
        let worker = loaded_worker_replying(&["Once", " upon", " a time"]);
        let stopper = worker.clone();
        let (sender, chunks) = mpsc::channel();

        // The user presses stop as soon as the first chunk shows up.
        let result = worker.send_message("Tell me a story".to_owned(), move |chunk: &str| {
            sender.send(chunk.to_owned()).unwrap();
            stopper.stop_generation();
        });

        assert_eq!(result, Ok(()));
        assert_eq!(chunks.try_iter().collect::<Vec<_>>(), ["Once"]);
        assert_eq!(
            worker.conversation().unwrap().messages.last(),
            Some(&message(RoleView::Assistant, "Once", true))
        );
    }

    #[test]
    fn a_stop_asked_for_between_replies_does_not_cancel_the_next_one() {
        let worker = loaded_worker_replying(&["Hi", "!"]);
        let (sink, chunks) = collecting_sink();

        worker.stop_generation();
        worker.send_message("Hello".to_owned(), sink).unwrap();

        assert_eq!(chunks.try_iter().collect::<Vec<_>>(), ["Hi", "!"]);
    }

    #[test]
    fn sending_before_any_model_is_loaded_returns_no_model_loaded() {
        let worker = worker_replying(&["Hi"]);
        let (sink, chunks) = collecting_sink();

        let result = worker.send_message("Hello".to_owned(), sink);

        assert_eq!(result, Err(ErrorCode::NoModelLoaded));
        assert_eq!(chunks.try_iter().count(), 0);
    }

    #[test]
    fn a_second_message_sent_during_a_reply_is_rejected_as_busy() {
        let result =
            during_a_reply(|worker| worker.send_message("Again".to_owned(), ignore_chunks));

        assert_eq!(result, Ok(Err(ErrorCode::Busy)));
    }

    #[test]
    fn loading_a_model_during_a_reply_is_rejected_as_busy() {
        let result = during_a_reply(|worker| worker.load_model(some_model_path()));

        assert_eq!(result, Ok(Err(ErrorCode::Busy)));
    }

    #[test]
    fn after_a_failed_request_the_next_one_is_accepted() {
        let worker = worker_replying(&["Hi"]);

        let refused = worker.send_message("Hello".to_owned(), ignore_chunks);
        worker.load_model(some_model_path()).unwrap();
        let accepted = worker.send_message("Hello".to_owned(), ignore_chunks);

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
    }

    #[test]
    fn an_empty_model_path_is_refused_as_invalid() {
        let worker = worker_replying(&["Hi"]);

        assert_eq!(
            worker.load_model(PathBuf::new()),
            Err(ErrorCode::InvalidModelPath)
        );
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

        assert_eq!(code, Some(ErrorCode::Internal));
        assert!(log.contains("disk full"), "log: {log:?}");
    }

    #[test]
    fn a_model_is_named_after_its_file() {
        let model = model_at(some_model_path()).unwrap();

        assert_eq!(model.display_name(), "tiny.gguf");
        assert_eq!(model.path(), some_model_path());
    }

    #[test]
    fn when_the_worker_thread_is_gone_every_request_says_so() {
        let (requests, inbox) = mpsc::channel();
        drop(inbox);
        let worker = ChatWorker {
            requests,
            busy: Arc::new(AtomicBool::new(false)),
            stop: Arc::new(AtomicBool::new(false)),
        };

        assert_eq!(worker.conversation(), Err(ErrorCode::EngineStopped));
        assert_eq!(
            worker.load_model(some_model_path()),
            Err(ErrorCode::EngineStopped)
        );
        // Asked twice: a failed request must not leave the worker "busy".
        for _ in 0..2 {
            assert_eq!(
                worker.send_message("Hello".to_owned(), ignore_chunks),
                Err(ErrorCode::EngineStopped)
            );
        }
    }
}
