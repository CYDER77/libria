//! The [`ChatWorker`]: the three threads behind the commands.
//!
//! The *coordinator* thread owns the conversations (repository, clock, id
//! generator), the library of model files and the [`GenerationQueue`],
//! and answers every request at once. The *engine* thread owns the
//! inference engine and only does the slow work: loading a model, writing
//! a reply. While the engine reads a long conversation or loads a model,
//! the coordinator keeps listing, opening, renaming, importing and
//! queueing. The *transfer* thread owns the downloader that fetches model
//! files, one at a time, from the [`DownloadQueue`] the coordinator keeps
//! with the library. The threads talk over channels, and each thread is
//! the only one to touch what it owns, so nothing needs a lock.

use std::io;
use std::panic::{self, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread;
use std::time::{Duration, Instant};

use libria_application::ApplicationError;
use libria_application::downloads::{
    DownloadId, DownloadJob, DownloadKey, DownloadQueue, FinishedDownload,
};
use libria_application::ports::{
    Clock, ConversationRepository, DownloadList, EngineDescription, IdGenerator, InferenceEngine,
    ModelDownloader, ModelLibrary, ReplyListener, SystemMemory, ThinkingControls,
};
use libria_application::queue::{GenerationQueue, StateChange};
use libria_application::use_cases::{self, FileJudge, ReplyJob, WrittenReply};
use libria_domain::{
    ContextUse, ConversationId, DownloadProgress, EngineAbilities, LocalModel, ModelSettings,
    RemotePackage, ReplyChoices, ReplyPart, ThinkingChoice,
};

use crate::error_code::code_of;
use crate::pacing::{PROGRESS_INTERVAL, ProgressPacer};
use crate::{
    ConversationSummaryView, ConversationView, DownloadView, ErrorCode, LoadFailureView,
    LoadedModelView, LocalModelView, ModelFailureView, ModelSettingsView, ThinkingControlsView,
};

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

/// Receives each piece of a reply, with its part, as soon as it is written.
type ChunkSink = Box<dyn FnMut(ReplyPart, &str) + Send>;

/// Where the coordinator posts the outcome of a request.
type Answer<T, E = ErrorCode> = Sender<Result<T, E>>;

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
/// sender on which to post its answer, or by the engine and transfer
/// threads, which report how their work goes.
enum Request {
    ImportModel {
        path: PathBuf,
        answer: Answer<LocalModelView, ModelFailureView>,
    },
    LoadModel {
        path: PathBuf,
        answer: Answer<LoadedModelView, LoadFailureView>,
    },
    ListModels {
        answer: Answer<Vec<LocalModelView>>,
    },
    RemoveModel {
        path: PathBuf,
        answer: Answer<()>,
    },
    /// A request about the downloads, answered at once.
    Download {
        action: DownloadAction,
        answer: Answer<()>,
    },
    ListDownloads {
        answer: Answer<Vec<DownloadView>>,
    },
    CreateConversation {
        thinking: ThinkingChoice,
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
    ContinueReply {
        id: ConversationId,
        waiter: Waiter,
    },
    RetryReply {
        id: ConversationId,
        waiter: Waiter,
    },
    EndReasoning {
        id: ConversationId,
        answer: Answer<()>,
    },
    SetThinking {
        id: ConversationId,
        thinking: ThinkingChoice,
        answer: Answer<()>,
    },
    StopGeneration {
        id: ConversationId,
        answer: Answer<()>,
    },
    /// The app closes; `done` hears once everything is recorded and closed.
    ShutDown {
        done: Sender<()>,
    },
    /// From the engine thread: how much of the context window a conversation
    /// takes.
    ContextMeasured {
        id: ConversationId,
        used: ContextUse,
    },
    /// From the engine thread: a load has ended.
    ModelLoaded {
        outcome: Result<LoadedModel, ApplicationError>,
        /// After a failure, whether the engine still holds the model loaded
        /// before.
        model_kept: bool,
        answer: Answer<LoadedModelView, LoadFailureView>,
    },
    /// From the engine thread: a reply has been written, or stopped.
    ReplyWritten(WrittenReply<Waiter>),
    /// From the engine thread: it panicked and has stopped.
    EngineStopped,
    /// From the transfer thread: how far a download has gone.
    DownloadProgress {
        id: DownloadId,
        progress: DownloadProgress,
    },
    /// From the transfer thread: a download has stopped.
    DownloadFinished(FinishedDownload),
    /// From the transfer thread: a download panicked, which stopped it.
    TransferStopped {
        id: DownloadId,
    },
}

/// What the user asks of the downloads.
enum DownloadAction {
    Start {
        package: RemotePackage,
        licence: Option<String>,
    },
    Pause(DownloadKey),
    Resume(DownloadKey),
    Cancel(DownloadKey),
}

/// What the engine says of the model it has just loaded.
struct LoadedModel {
    thinking: ThinkingControls,
    settings: Option<ModelSettings>,
}

/// What the engine thread is asked to do.
enum EngineJob {
    Load {
        model: LocalModel,
        answer: Answer<LoadedModelView, LoadFailureView>,
    },
    Write(ReplyJob<Waiter>),
}

/// The handle waiting for a reply: it gets the reply's pieces on the
/// engine thread as they are written, then the outcome.
struct Waiter {
    conversation: ConversationId,
    on_chunk: ChunkSink,
    answer: Answer<()>,
    /// Hears what the conversation takes of the context window: all the
    /// window's events come from the coordinator.
    coordinator: Sender<Request>,
}

impl ReplyListener for Waiter {
    fn on_chunk(&mut self, part: ReplyPart, chunk: &str) {
        (self.on_chunk)(part, chunk);
    }

    fn on_context(&mut self, used: ContextUse) {
        // Fails only when the coordinator has stopped.
        let _ = self.coordinator.send(Request::ContextMeasured {
            id: self.conversation,
            used,
        });
    }

    fn on_end(self, outcome: Result<(), ApplicationError>) {
        // Fails only when the handle no longer waits; no one is left to tell.
        let _ = self.answer.send(outcome.map_err(code_of));
    }
}

/// The ports the worker's threads own: the engine, on the engine thread;
/// the downloader that fetches files, on the transfer thread; the others,
/// on the coordinator thread.
///
/// The fields are public because it is plain data. The ports are boxed
/// trait objects (`Box<dyn …>`) rather than generic parameters: the use
/// cases take them as `dyn` anyway, and the struct stays readable.
pub struct WorkerPorts {
    /// Loads models and writes replies.
    pub engine: Box<dyn InferenceEngine + Send>,
    /// What the engine of GGUF models can run: a file to import or to
    /// download that holds something else is refused.
    pub gguf_engine: Box<dyn EngineDescription + Send>,
    /// How much memory the computer has: a file to download that needs more
    /// is refused.
    pub memory: Box<dyn SystemMemory + Send>,
    /// Keeps the conversations.
    pub repository: Box<dyn ConversationRepository + Send>,
    /// Keeps the list of model files.
    pub library: Box<dyn ModelLibrary + Send>,
    /// Tells the time.
    pub clock: Box<dyn Clock + Send>,
    /// Makes the conversations' ids.
    pub ids: Box<dyn IdGenerator + Send>,
    /// Downloads model files, one at a time.
    pub transfers: Box<dyn ModelDownloader + Send>,
    /// Measures and deletes what downloads left on disk while `transfers`
    /// downloads: it works on the same folder.
    pub downloads: Box<dyn ModelDownloader + Send>,
    /// Keeps the downloads asked for and not ended, for the app's next
    /// start; the worker puts those of the last run back, paused.
    pub download_list: Box<dyn DownloadList + Send>,
}

/// Where the worker tells the window what changed, each on the
/// coordinator thread. [`WorkerEvents::default`] tells no one.
pub struct WorkerEvents {
    /// Hears every change of a conversation's generation state.
    pub on_state: Box<dyn FnMut(StateChange) + Send>,
    /// Hears how much of the model's context window a conversation takes,
    /// before each reply and after it.
    pub on_context: Box<dyn FnMut(ConversationId, ContextUse) + Send>,
    /// Hears the whole list of downloads each time one of them changes.
    pub on_downloads: Box<dyn FnMut(Vec<DownloadView>) + Send>,
    /// Hears that a download added a model to the library.
    pub on_library: Box<dyn FnMut() + Send>,
}

impl Default for WorkerEvents {
    fn default() -> Self {
        Self {
            on_state: Box::new(|_| {}),
            on_context: Box::new(|_, _| {}),
            on_downloads: Box::new(|_| {}),
            on_library: Box::new(|| {}),
        }
    }
}

impl ChatWorker {
    /// Starts the coordinator thread, which takes the ports that keep the
    /// conversations, the library of model files and what downloads left;
    /// the engine thread, which takes the engine; and the transfer thread,
    /// which takes the downloader that fetches files. `events` hears what
    /// changes, on the coordinator thread. Fails only when the operating
    /// system cannot start a thread.
    pub fn spawn(ports: WorkerPorts, events: WorkerEvents) -> io::Result<Self> {
        let WorkerPorts {
            engine,
            gguf_engine,
            memory,
            repository,
            library,
            clock,
            ids,
            transfers,
            downloads,
            download_list,
        } = ports;
        let abilities = gguf_engine.abilities();
        let (requests, inbox) = mpsc::channel();
        let (jobs, engine_inbox) = mpsc::channel();
        let reports = requests.clone();
        thread::Builder::new()
            .name("libria-engine".to_owned())
            .spawn(move || run_engine(engine, engine_inbox, reports))?;
        let (transfer_jobs, transfer_inbox) = mpsc::channel();
        let reports = requests.clone();
        thread::Builder::new()
            .name("libria-download".to_owned())
            .spawn(move || {
                let judge = FileJudge {
                    engine: gguf_engine.as_ref(),
                    memory: memory.as_ref(),
                };
                run_transfers(transfers, judge, transfer_inbox, reports);
            })?;
        let coordinator = Coordinator {
            repository,
            library,
            gguf_engine: abilities,
            clock,
            ids,
            queue: GenerationQueue::new(),
            choices: ReplyChoices::default(),
            engine: jobs,
            loaded: None,
            loading: None,
            downloads: DownloadQueue::new(),
            downloader: downloads,
            download_list,
            transfers: transfer_jobs,
            events,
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
    pub fn import_model(&self, path: PathBuf) -> Result<LocalModelView, ModelFailureView> {
        self.ask(|answer| Request::ImportModel { path, answer })
    }

    /// Loads the model of the library whose file is at `path` in place of
    /// the current model, and returns once it is loaded, with what can be
    /// asked of its thinking and what it runs with. Refused with
    /// [`ErrorCode::ModelNotInLibrary`] when no model of the library has
    /// this path, and with [`ErrorCode::ModelInUse`] while a reply is
    /// queued or being written. The failure says whether the current model
    /// stays loaded.
    pub fn load_model(&self, path: PathBuf) -> Result<LoadedModelView, LoadFailureView> {
        self.ask(|answer| Request::LoadModel { path, answer })
    }

    /// Every model of the library, in the order they were added, those
    /// whose file was missing included.
    pub fn list_models(&self) -> Result<Vec<LocalModelView>, ErrorCode> {
        self.ask(|answer| Request::ListModels { answer })
    }

    /// Takes the model at `path` out of the library, deleting its file
    /// when it was downloaded. Refused with [`ErrorCode::ModelLoaded`] for
    /// the model loaded, or being loaded.
    pub fn remove_model(&self, path: PathBuf) -> Result<(), ErrorCode> {
        self.ask(|answer| Request::RemoveModel { path, answer })
    }

    /// Every download not ended yet, in the order they were asked.
    pub fn list_downloads(&self) -> Result<Vec<DownloadView>, ErrorCode> {
        self.ask(|answer| Request::ListDownloads { answer })
    }

    /// Queues the download of the model `package`, of a repository
    /// published under `licence`, which the user accepted; or resumes it
    /// when it is paused or failed. Returns at once: its files are fetched
    /// on the transfer thread, one at a time, and the model enters the
    /// library once all of them are complete.
    pub fn start_download(
        &self,
        package: RemotePackage,
        licence: Option<String>,
    ) -> Result<(), ErrorCode> {
        self.download(DownloadAction::Start { package, licence })
    }

    /// Pauses the download of `key`, keeping what arrived.
    pub fn pause_download(&self, key: DownloadKey) -> Result<(), ErrorCode> {
        self.download(DownloadAction::Pause(key))
    }

    /// Queues the paused or failed download of `key` again.
    pub fn resume_download(&self, key: DownloadKey) -> Result<(), ErrorCode> {
        self.download(DownloadAction::Resume(key))
    }

    /// Cancels the download of `key` and deletes what arrived.
    pub fn cancel_download(&self, key: DownloadKey) -> Result<(), ErrorCode> {
        self.download(DownloadAction::Cancel(key))
    }

    fn download(&self, action: DownloadAction) -> Result<(), ErrorCode> {
        self.ask(|answer| Request::Download { action, answer })
    }

    /// Starts a new, empty conversation, where the model thinks before it
    /// answers if `thinking`, and returns it.
    pub fn create_conversation(
        &self,
        thinking: ThinkingChoice,
    ) -> Result<ConversationView, ErrorCode> {
        self.ask(|answer| Request::CreateConversation { thinking, answer })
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
    /// the reply to `on_chunk`, with its part, as soon as it is written.
    /// Returns once the reply has ended (finished, stopped, cut or failed),
    /// or once it was withdrawn before starting.
    pub fn send_message(
        &self,
        id: ConversationId,
        text: String,
        on_chunk: impl FnMut(ReplyPart, &str) + Send + 'static,
    ) -> Result<(), ErrorCode> {
        self.ask(|answer| Request::SendMessage {
            id,
            text,
            waiter: self.waiter(id, on_chunk, answer),
        })
    }

    /// Has the model go on with its last reply in the conversation `id`,
    /// which its length had cut, in its turn and with `on_chunk` as in
    /// [`ChatWorker::send_message`].
    pub fn continue_reply(
        &self,
        id: ConversationId,
        on_chunk: impl FnMut(ReplyPart, &str) + Send + 'static,
    ) -> Result<(), ErrorCode> {
        self.ask(|answer| Request::ContinueReply {
            id,
            waiter: self.waiter(id, on_chunk, answer),
        })
    }

    /// Asks the model again for the answer the last message of the
    /// conversation `id` did not get, in its turn and with `on_chunk` as in
    /// [`ChatWorker::send_message`].
    pub fn retry_reply(
        &self,
        id: ConversationId,
        on_chunk: impl FnMut(ReplyPart, &str) + Send + 'static,
    ) -> Result<(), ErrorCode> {
        self.ask(|answer| Request::RetryReply {
            id,
            waiter: self.waiter(id, on_chunk, answer),
        })
    }

    /// Asks the reply being written in the conversation `id` to end its
    /// reasoning and answer. Does nothing when none is, or when the model
    /// cannot be asked, and returns at once.
    pub fn end_reasoning(&self, id: ConversationId) -> Result<(), ErrorCode> {
        self.ask(|answer| Request::EndReasoning { id, answer })
    }

    /// Lets the model think before its next replies in the conversation
    /// `id`, or tells it not to; one being written goes on as it began.
    pub fn set_thinking(
        &self,
        id: ConversationId,
        thinking: ThinkingChoice,
    ) -> Result<(), ErrorCode> {
        self.ask(|answer| Request::SetThinking {
            id,
            thinking,
            answer,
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

    /// Who waits for a reply in `conversation`.
    fn waiter(
        &self,
        conversation: ConversationId,
        on_chunk: impl FnMut(ReplyPart, &str) + Send + 'static,
        answer: Answer<()>,
    ) -> Waiter {
        Waiter {
            conversation,
            on_chunk: Box::new(on_chunk),
            answer,
            coordinator: self.requests.clone(),
        }
    }

    /// Posts a request and waits for the coordinator's answer.
    fn ask<T, E: From<ErrorCode>>(
        &self,
        request: impl FnOnce(Answer<T, E>) -> Request,
    ) -> Result<T, E> {
        let (answer, answered) = mpsc::channel();
        // Both steps fail only when the coordinator has stopped.
        self.requests
            .send(request(answer))
            .map_err(|_| ErrorCode::EngineStopped)?;
        answered.recv().map_err(|_| ErrorCode::EngineStopped)?
    }
}

/// What lives on the coordinator thread.
struct Coordinator {
    repository: Box<dyn ConversationRepository + Send>,
    library: Box<dyn ModelLibrary + Send>,
    /// What a GGUF file to import is checked against.
    gguf_engine: EngineAbilities,
    clock: Box<dyn Clock + Send>,
    ids: Box<dyn IdGenerator + Send>,
    queue: GenerationQueue<Waiter>,
    /// What the user chose for the replies: nothing yet, the settings cannot
    /// be edited.
    choices: ReplyChoices,
    /// Where jobs for the engine thread are posted.
    engine: Sender<EngineJob>,
    /// The path of the model loaded: it may not leave the library meanwhile.
    loaded: Option<PathBuf>,
    /// The path of the model being loaded. The one before stays loaded if
    /// the engine refuses this one, so neither may leave the library.
    loading: Option<PathBuf>,
    downloads: DownloadQueue,
    /// Measures and deletes what downloads left, here.
    downloader: Box<dyn ModelDownloader + Send>,
    /// Keeps the downloads for the app's next start.
    download_list: Box<dyn DownloadList + Send>,
    /// Where downloads are posted for the transfer thread.
    transfers: Sender<DownloadJob>,
    events: WorkerEvents,
    /// Set once the app closes: who waits for the worker to be done.
    closing: Option<Sender<()>>,
}

impl Coordinator {
    /// Handles requests one at a time, starting the next reply and the next
    /// download and pushing what changed after each, until the engine thread has stopped or
    /// the app closes and no reply is being written any more. Leaving drops
    /// every waiting handle, which then hears [`ErrorCode::EngineStopped`],
    /// and closes the repository.
    fn run(mut self, inbox: Receiver<Request>) {
        // Before any request, so the window's first list already has them.
        self.restore_downloads();
        for request in inbox {
            if let Request::EngineStopped = request {
                break;
            }
            self.handle(request);
            // Once closing, no new reply nor download starts.
            if self.closing.is_none() {
                self.start_next_reply();
                self.start_next_download();
            }
            self.keep_downloads();
            for change in self.queue.take_state_changes() {
                (self.events.on_state)(change);
            }
            if self.downloads.take_changed() {
                let views = self.download_views();
                (self.events.on_downloads)(views);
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
            Request::ModelLoaded {
                outcome,
                model_kept,
                answer,
            } => {
                let _ = answer.send(self.end_load(outcome, model_kept));
            }
            Request::ContextMeasured { id, used } => (self.events.on_context)(id, used),
            Request::ListModels { answer } => {
                let _ = answer.send(self.list_models());
            }
            Request::RemoveModel { path, answer } => {
                let in_use: Vec<PathBuf> =
                    self.loaded.iter().chain(&self.loading).cloned().collect();
                let removed = use_cases::remove_local_model(self.library.as_mut(), &path, &in_use);
                let _ = answer.send(removed.map_err(code_of));
            }
            Request::Download { action, answer } => {
                let _ = answer.send(self.act_on_download(action));
            }
            Request::ListDownloads { answer } => {
                let _ = answer.send(Ok(self.download_views()));
            }
            Request::DownloadProgress { id, progress } => {
                self.downloads.report_progress(id, progress);
            }
            Request::DownloadFinished(finished) => self.finish_download(finished),
            Request::TransferStopped { id } => self.downloads.transfer_stopped(id),
            Request::CreateConversation { thinking, answer } => {
                let _ = answer.send(self.create_conversation(thinking));
            }
            Request::ListConversations { answer } => {
                let _ = answer.send(self.list_conversations());
            }
            Request::OpenConversation { id, answer } => {
                let _ = answer.send(self.open_conversation(id));
            }
            Request::RenameConversation { id, title, answer } => {
                let renamed = use_cases::rename_conversation(self.repository.as_mut(), id, &title);
                let _ = answer.send(renamed.map_err(code_of));
            }
            Request::DeleteConversation { id, answer } => {
                let deleted =
                    use_cases::delete_conversation(self.repository.as_mut(), &mut self.queue, id);
                let _ = answer.send(deleted.map_err(code_of));
            }
            Request::SendMessage { id, text, waiter } => use_cases::submit_message(
                &mut self.queue,
                self.repository.as_mut(),
                self.clock.as_ref(),
                id,
                &text,
                waiter,
            ),
            Request::ContinueReply { id, waiter } => {
                use_cases::continue_reply(&mut self.queue, self.repository.as_ref(), id, waiter);
            }
            Request::RetryReply { id, waiter } => {
                use_cases::retry_reply(&mut self.queue, self.repository.as_ref(), id, waiter);
            }
            Request::EndReasoning { id, answer } => {
                self.queue.end_reasoning(id);
                let _ = answer.send(Ok(()));
            }
            Request::SetThinking {
                id,
                thinking,
                answer,
            } => {
                let set = use_cases::set_thinking(self.repository.as_mut(), id, thinking);
                let _ = answer.send(set.map_err(code_of));
            }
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

    fn import_model(&mut self, path: &Path) -> Result<LocalModelView, ModelFailureView> {
        let model = use_cases::import_local_file(
            self.library.as_mut(),
            &self.gguf_engine,
            self.clock.as_ref(),
            path,
        )
        .map_err(ModelFailureView::logged)?;
        Ok(LocalModelView::from(&model))
    }

    /// Hands the model of the library at `path` to the engine, unless there
    /// is none or the queue refuses a load now.
    fn load_model(&mut self, path: &Path, answer: Answer<LoadedModelView, LoadFailureView>) {
        match self.model_to_load(path) {
            Ok(model) => self.to_engine(EngineJob::Load { model, answer }),
            Err(refused) => {
                let _ = answer.send(Err(self.load_failure(refused)));
            }
        }
    }

    /// The engine is done with the load of the model being loaded:
    /// `model_kept` says, of a failed one, whether the model before still
    /// is loaded.
    fn end_load(
        &mut self,
        outcome: Result<LoadedModel, ApplicationError>,
        model_kept: bool,
    ) -> Result<LoadedModelView, LoadFailureView> {
        self.queue.end_model_load();
        let new_model = self.loading.take();
        if outcome.is_ok() {
            self.loaded = new_model;
        } else if !model_kept {
            self.loaded = None;
        }
        outcome
            .map(|loaded| LoadedModelView {
                thinking: ThinkingControlsView::new(
                    loaded.thinking,
                    loaded.settings.as_ref(),
                    &self.choices,
                ),
                settings: loaded
                    .settings
                    .map(|settings| ModelSettingsView::new(&settings, &self.choices)),
            })
            .map_err(|error| self.load_failure(error))
    }

    fn load_failure(&self, error: ApplicationError) -> LoadFailureView {
        LoadFailureView {
            failure: ModelFailureView::logged(error),
            // While another model loads, the one before may be about to go.
            model_kept: self.loaded.is_some() && self.loading.is_none(),
        }
    }

    /// The model of the library at `path`, once the queue has let a load
    /// begin. The model is looked up first, so that a path not in the
    /// library leaves the queue as it was.
    fn model_to_load(&mut self, path: &Path) -> Result<LocalModel, ApplicationError> {
        let model = use_cases::find_local_model(self.library.as_ref(), path)?;
        self.queue.begin_model_load()?;
        self.loading = Some(path.to_owned());
        Ok(model)
    }

    /// Hands the next reply to the engine, when it is free and one waits.
    fn start_next_reply(&mut self) {
        let next =
            use_cases::start_next_reply(&mut self.queue, self.repository.as_ref(), self.choices);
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

    fn list_models(&self) -> Result<Vec<LocalModelView>, ErrorCode> {
        let models = use_cases::list_local_models(self.library.as_ref()).map_err(code_of)?;
        Ok(models.iter().map(LocalModelView::from).collect())
    }

    fn act_on_download(&mut self, action: DownloadAction) -> Result<(), ErrorCode> {
        match action {
            DownloadAction::Start { package, licence } => {
                use_cases::request_download(
                    &mut self.downloads,
                    self.downloader.as_ref(),
                    package,
                    licence,
                );
            }
            DownloadAction::Pause(key) => self.downloads.pause(&key),
            DownloadAction::Resume(key) => self.downloads.resume(&key),
            DownloadAction::Cancel(key) => {
                use_cases::cancel_download(&mut self.downloads, self.downloader.as_mut(), &key)
                    .map_err(code_of)?;
            }
        }
        Ok(())
    }

    /// Puts back, paused, the downloads the last run of the app left. The
    /// app works without them, so a failure is only logged.
    fn restore_downloads(&mut self) {
        if let Err(error) = use_cases::restore_downloads(
            &mut self.downloads,
            self.download_list.as_mut(),
            self.library.as_ref(),
            self.downloader.as_ref(),
        ) {
            tracing::warn!("could not restore the downloads of the last run: {error}");
        }
    }

    /// Keeps the downloads for the app's next start, when one was asked
    /// for or left. Losing them costs only the user asking again, so a
    /// failure is only logged.
    fn keep_downloads(&mut self) {
        if let Err(error) =
            use_cases::keep_downloads(&mut self.downloads, self.download_list.as_mut())
        {
            tracing::warn!("could not keep the downloads for the next start: {error}");
        }
    }

    /// Hands the next download to the transfer thread, when it is free and
    /// one waits.
    fn start_next_download(&mut self) {
        if let Some(job) = self.downloads.start_next() {
            // Fails only when the transfer thread has stopped, which it
            // does only once this coordinator is gone: it outlives a
            // download that panics.
            let _ = self.transfers.send(job);
        }
    }

    /// Records how a download ended; a complete one has entered the
    /// library, which the window is told. The files of a download
    /// cancelled as its transfer ended are deleted here; no one waits to
    /// hear that they could not be, so it is only logged.
    fn finish_download(&mut self, finished: FinishedDownload) {
        if let Some(error) = finished.error() {
            // Logs the details its code drops.
            code_of(error.clone());
        }
        let finished = use_cases::finish_download(
            &mut self.downloads,
            self.downloader.as_mut(),
            self.library.as_mut(),
            self.clock.as_ref(),
            finished,
        );
        match finished {
            Ok(Some(_)) => (self.events.on_library)(),
            Ok(None) => {}
            Err(error) => {
                tracing::warn!("could not delete the files of a cancelled download: {error}");
            }
        }
    }

    fn download_views(&self) -> Vec<DownloadView> {
        self.downloads.downloads().map(DownloadView::from).collect()
    }

    fn create_conversation(
        &mut self,
        thinking: ThinkingChoice,
    ) -> Result<ConversationView, ErrorCode> {
        let conversation = use_cases::create_conversation(
            self.repository.as_mut(),
            self.clock.as_ref(),
            self.ids.as_mut(),
            thinking,
        )
        .map_err(code_of)?;
        Ok(ConversationView::new(
            &conversation,
            self.queue.state(conversation.id()),
        ))
    }

    fn list_conversations(&self) -> Result<Vec<ConversationSummaryView>, ErrorCode> {
        let summaries = use_cases::list_conversations(self.repository.as_ref()).map_err(code_of)?;
        Ok(summaries
            .iter()
            .map(|summary| ConversationSummaryView::new(summary, self.queue.state(summary.id)))
            .collect())
    }

    fn open_conversation(&self, id: ConversationId) -> Result<ConversationView, ErrorCode> {
        let conversation =
            use_cases::open_conversation(self.repository.as_ref(), id).map_err(code_of)?;
        Ok(ConversationView::new(&conversation, self.queue.state(id)))
    }
}

/// The transfer thread: runs each download in turn and reports its
/// progress and its end to the coordinator. A panic stops only the
/// download it happens in, which fails: each download starts again from
/// what is on disk, so the thread goes on with the next one. `judge` tells,
/// from a file's first bytes, whether it is worth going on.
fn run_transfers(
    mut downloader: Box<dyn ModelDownloader + Send>,
    judge: FileJudge<'_>,
    jobs: Receiver<DownloadJob>,
    coordinator: Sender<Request>,
) {
    for job in jobs {
        let id = job.id();
        let mut pacer = ProgressPacer::every(PROGRESS_INTERVAL);
        // Reporting fails only when the coordinator has stopped; the
        // download ends all the same, and the next send says so.
        let report = |progress| {
            let _ = coordinator.send(Request::DownloadProgress { id, progress });
        };
        // As on the engine thread, `catch_unwind` turns a panic into an
        // `Err`. `AssertUnwindSafe` vouches that nothing half-changed is
        // used afterwards: the next download reads the disk again.
        let finished = panic::catch_unwind(AssertUnwindSafe(|| {
            use_cases::run_download(downloader.as_mut(), &judge, job, &mut |progress| {
                if let Some(due) = pacer.offer(progress, Instant::now()) {
                    report(due);
                }
            })
        }));
        if let Some(last) = pacer.take_held() {
            report(last);
        }
        let ended = finished.map_or_else(
            |_| {
                tracing::error!("a download panicked; it has stopped, keeping what arrived");
                Request::TransferStopped { id }
            },
            Request::DownloadFinished,
        );
        if coordinator.send(ended).is_err() {
            return;
        }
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
        EngineJob::Load { model, answer } => {
            let outcome = use_cases::load_model(engine, &model).map(|()| LoadedModel {
                thinking: engine.thinking_controls(),
                settings: engine.settings(),
            });
            Request::ModelLoaded {
                model_kept: outcome.is_err() && engine.loaded_model().is_some(),
                outcome,
                answer,
            }
        }
        EngineJob::Write(job) => Request::ReplyWritten(use_cases::write_reply(engine, job)),
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::mpsc::{Receiver, RecvTimeoutError};
    use std::thread;
    use std::time::Duration;

    use libria_application::downloads::DownloadKey;
    use libria_application::fakes::{
        FakeClock, FakeConversationRepository, FakeDownloadList, FakeEngine, FakeEngineDescription,
        FakeIdGenerator, FakeModelDownloader, FakeModelLibrary, FakeSystemMemory, gguf_abilities,
        gguf_chat_header,
    };
    use libria_application::ports::{
        DownloadError, DownloadList, DownloadListener, DownloadOutcome, InferenceError,
        ModelLibrary, NextStep, OnChunk, RepositoryError, SavedDownload, StopReason,
    };
    use libria_application::queue::GenerationState;
    use libria_domain::{
        Conversation, DownloadProgress, FileHeader, GenerationParams, HeaderFacts, MaxTokens,
        MemoryShortage, Message, ModelDescriptor, ModelFile, ModelFormat, ModelPackage, Reason,
        ReasoningEffort, RemoteFile, RepositoryId, SamplingSetting, SamplingValue, SettingSource,
        Sha256, Timestamp,
    };
    use libria_store::{SqliteConversationRepository, SqliteModelLibrary};
    use tempfile::TempDir;
    use uuid::Uuid;

    use super::*;
    use crate::views::ModelOriginView;
    use crate::views::parse_id;
    use crate::{
        DownloadStateView, FormatView, GenerationStateView, InterruptionView, MessageView,
        ReasoningEffortView, RoleView,
    };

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
        let model = LocalModel::imported(
            some_model_path(),
            64,
            ModelFormat::Gguf,
            Timestamp::from_unix_millis(0),
        )
        .unwrap();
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
        let events = WorkerEvents {
            on_state: Box::new(move |change| {
                // The test may have stopped listening; that is its choice.
                let _ = sender.send(change);
            }),
            ..WorkerEvents::default()
        };
        let worker = ChatWorker::spawn(ports(engine, repository, library()), events).unwrap();
        (worker, states)
    }

    /// The ports of a worker driving `engine`, `repository` and `library`,
    /// with fake time and ids, and a fake downloader with all the space it
    /// needs.
    fn ports(
        engine: impl InferenceEngine + Send + 'static,
        repository: impl ConversationRepository + Send + 'static,
        library: impl ModelLibrary + Send + 'static,
    ) -> WorkerPorts {
        ports_downloading_with(engine, repository, library, FakeModelDownloader::default())
    }

    /// The same, with `downloader` and a clone of it, on the same fake
    /// disk, for downloads.
    fn ports_downloading_with(
        engine: impl InferenceEngine + Send + 'static,
        repository: impl ConversationRepository + Send + 'static,
        library: impl ModelLibrary + Send + 'static,
        downloader: impl ModelDownloader + Clone + Send + 'static,
    ) -> WorkerPorts {
        WorkerPorts {
            engine: Box::new(engine),
            gguf_engine: Box::new(FakeEngineDescription::new(gguf_abilities())),
            memory: Box::new(FakeSystemMemory::with_available(16_000_000_000)),
            repository: Box::new(repository),
            library: Box::new(library),
            clock: Box::new(FakeClock::default()),
            ids: Box::new(FakeIdGenerator::default()),
            transfers: Box::new(downloader.clone()),
            downloads: Box::new(downloader),
            download_list: Box::new(FakeDownloadList::default()),
        }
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

    /// The code of the failed load of the model at `path`.
    fn load_error(worker: &ChatWorker, path: PathBuf) -> ErrorCode {
        worker.load_model(path).unwrap_err().failure.code
    }

    /// The code of the refused import of the file at `path`.
    fn import_error(worker: &ChatWorker, path: PathBuf) -> ErrorCode {
        worker.import_model(path).unwrap_err().code
    }

    fn new_conversation(worker: &ChatWorker) -> ConversationId {
        parse_id(
            &worker
                .create_conversation(ThinkingChoice::default())
                .unwrap()
                .id,
        )
        .unwrap()
    }

    /// A chunk sink that hands every chunk over to the test, and the end
    /// where the test reads them.
    fn collecting_sink() -> (
        impl FnMut(ReplyPart, &str) + Send + 'static,
        Receiver<String>,
    ) {
        let (sender, received) = mpsc::channel();
        let sink = move |_: ReplyPart, chunk: &str| sender.send(chunk.to_owned()).unwrap();
        (sink, received)
    }

    fn ignore_chunks(_part: ReplyPart, _chunk: &str) {}

    fn message(role: RoleView, text: &str, interruption: Option<InterruptionView>) -> MessageView {
        MessageView {
            role,
            text: text.to_owned(),
            reasoning: None,
            interruption,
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
        let sink = move |_: ReplyPart, _: &str| {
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

        assert!(worker.load_model(some_model_path()).is_ok());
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
                message(RoleView::User, "Hi", None),
                message(RoleView::Assistant, "Hello!", None),
            ]
        );
        assert_eq!(opened.title.as_deref(), Some("Hi"));
        assert_eq!(opened.state, GenerationStateView::Idle);
    }

    #[test]
    fn a_new_conversation_is_empty_idle_and_listed() {
        let worker = worker_replying(&["Hi"]);

        let created = worker
            .create_conversation(ThinkingChoice::default())
            .unwrap();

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
            move |_: ReplyPart, chunk: &str| {
                sender.send(chunk.to_owned()).unwrap();
                stopper.stop_generation(conversation).unwrap();
            },
        );

        assert_eq!(result, Ok(()));
        assert_eq!(chunks.try_iter().collect::<Vec<_>>(), ["Once"]);
        let opened = worker.open_conversation(conversation).unwrap();
        assert_eq!(
            opened.messages.last(),
            Some(&message(
                RoleView::Assistant,
                "Once",
                Some(InterruptionView::Stopped)
            ))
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
                worker
                    .create_conversation(ThinkingChoice::default())
                    .map(|_| ()),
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

        assert_eq!(
            result.map(|refused| refused.map_err(|error| (error.failure.code, error.model_kept))),
            Ok(Err((ErrorCode::ModelInUse, true)))
        );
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
        let sink = move |part: ReplyPart, chunk: &str| {
            first_sink(part, chunk);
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

    /// An engine whose model thinks "Hmm", ".", then answers "Hi", "!".
    fn thinker() -> FakeEngine {
        let controls = ThinkingControls {
            can_be_turned_off: true,
            can_be_ended: true,
            efforts: vec![ReasoningEffort::Low],
        };
        FakeEngine::replying(&["Hi", "!"]).thinking(&["Hmm", "."], controls)
    }

    #[test]
    fn a_loaded_model_says_what_can_be_asked_of_its_thinking() {
        let worker = worker_with(thinker(), FakeConversationRepository::default());

        let controls = worker.load_model(some_model_path()).unwrap().thinking;

        assert!(controls.can_be_turned_off);
        assert!(controls.can_be_ended);
        assert_eq!(controls.efforts, [ReasoningEffortView::Low]);
    }

    #[test]
    fn a_loaded_model_says_what_it_runs_with() {
        let temperature = SamplingValue {
            setting: SamplingSetting::Temperature,
            value: 0.5,
            source: SettingSource::Model,
        };
        let engine = FakeEngine::default()
            .with_context_window(16_384)
            .sampling_with(vec![temperature]);
        let worker = worker_with(engine, FakeConversationRepository::default());

        let settings = worker.load_model(some_model_path()).unwrap().settings;

        let settings = settings.unwrap();
        assert_eq!(settings.context_tokens, 16_384);
        assert_eq!(settings.reply_tokens, 4_096);
        assert_eq!(settings.sampling, [temperature.into()]);
    }

    #[test]
    fn the_room_a_conversation_takes_is_told_before_its_reply_and_after() {
        let engine = FakeEngine::replying(&["Hi", " there"]).with_context_window(100);
        let (sender, heard) = mpsc::channel();
        let events = WorkerEvents {
            on_context: Box::new(move |conversation, used| {
                sender.send((conversation, used)).unwrap();
            }),
            ..WorkerEvents::default()
        };
        let ports = ports(engine, FakeConversationRepository::default(), library());
        let worker = ChatWorker::spawn(ports, events).unwrap();
        let conversation = new_conversation(&worker);

        worker
            .send_message(conversation, "How are you?".to_owned(), ignore_chunks)
            .unwrap();

        let told: Vec<_> = heard.try_iter().collect();
        let [(first, before), (second, after)] = told[..] else {
            panic!("{told:?}");
        };
        assert_eq!([first, second], [conversation; 2]);
        assert_eq!((before.tokens, before.window), (3, 100));
        assert!(after.tokens > before.tokens, "{told:?}");
    }

    #[test]
    fn each_piece_of_a_reply_comes_with_its_part_and_the_reasoning_is_kept_apart() {
        let worker = worker_with(thinker(), FakeConversationRepository::default());
        let conversation = new_conversation(&worker);
        let (sender, pieces) = mpsc::channel();

        worker
            .send_message(conversation, "Hello".to_owned(), move |part, text| {
                sender.send((part, text.to_owned())).unwrap();
            })
            .unwrap();

        assert_eq!(
            pieces.try_iter().collect::<Vec<_>>(),
            [
                (ReplyPart::Reasoning, "Hmm".to_owned()),
                (ReplyPart::Reasoning, ".".to_owned()),
                (ReplyPart::Answer, "Hi".to_owned()),
                (ReplyPart::Answer, "!".to_owned()),
            ]
        );
        let opened = worker.open_conversation(conversation).unwrap();
        assert_eq!(opened.messages[1].reasoning.as_deref(), Some("Hmm."));
        assert_eq!(opened.messages[1].text, "Hi!");
    }

    #[test]
    fn asked_to_end_its_reasoning_the_model_answers() {
        let worker = worker_with(thinker(), FakeConversationRepository::default());
        let conversation = new_conversation(&worker);
        let hurried = worker.clone();

        worker
            .send_message(conversation, "Hello".to_owned(), move |part, _| {
                if part == ReplyPart::Reasoning {
                    hurried.end_reasoning(conversation).unwrap();
                }
            })
            .unwrap();

        let opened = worker.open_conversation(conversation).unwrap();
        assert_eq!(opened.messages[1].reasoning.as_deref(), Some("Hmm"));
        assert_eq!(opened.messages[1].text, "Hi!");
    }

    #[test]
    fn whether_to_think_is_chosen_for_each_conversation() {
        let worker = worker_with(thinker(), FakeConversationRepository::default());
        let at_once = ThinkingChoice {
            enabled: false,
            ..ThinkingChoice::default()
        };
        let created = worker.create_conversation(at_once).unwrap();
        let conversation = parse_id(&created.id).unwrap();
        let reasoning_of_the_reply = || {
            worker
                .send_message(conversation, "Hello".to_owned(), ignore_chunks)
                .unwrap();
            let mut messages = worker.open_conversation(conversation).unwrap().messages;
            messages.pop().unwrap().reasoning
        };

        assert!(!created.thinking.enabled);
        assert_eq!(reasoning_of_the_reply(), None);
        worker
            .set_thinking(conversation, ThinkingChoice::default())
            .unwrap();
        assert_eq!(reasoning_of_the_reply().as_deref(), Some("Hmm."));
        assert!(
            worker
                .open_conversation(conversation)
                .unwrap()
                .thinking
                .enabled
        );
    }

    #[test]
    fn a_reply_cut_by_its_length_goes_on_in_the_same_message() {
        // Longer than a reply may be.
        let words = vec!["word "; 3_000];
        let worker = loaded_worker_replying(&words);
        let conversation = new_conversation(&worker);
        worker
            .send_message(conversation, "A story".to_owned(), ignore_chunks)
            .unwrap();
        let cut = worker.open_conversation(conversation).unwrap().messages;
        let (sink, chunks) = collecting_sink();

        worker.continue_reply(conversation, sink).unwrap();

        let limit = MaxTokens::default().value();
        assert_eq!(
            cut[1].interruption,
            Some(InterruptionView::MaxTokens { tokens: limit })
        );
        let opened = worker.open_conversation(conversation).unwrap();
        assert_eq!(opened.messages.len(), 2);
        let rest: String = chunks.try_iter().collect();
        assert_eq!(opened.messages[1].text, format!("{}{rest}", cut[1].text));
    }

    #[test]
    fn a_message_without_an_answer_gets_one_without_being_sent_again() {
        let conversation = ConversationId::from_uuid(Uuid::from_u128(7));
        let now = Timestamp::from_unix_millis(1_000);
        let mut unanswered = Conversation::new(conversation, now);
        unanswered.add_user_message("Hello", now).unwrap();
        let mut repository = FakeConversationRepository::default();
        repository.save(&unanswered).unwrap();
        let worker = worker_with(FakeEngine::replying(&["Hi", "!"]), repository);
        worker.load_model(some_model_path()).unwrap();
        let (sink, chunks) = collecting_sink();

        worker.retry_reply(conversation, sink).unwrap();

        assert_eq!(chunks.try_iter().collect::<String>(), "Hi!");
        let texts = || {
            let messages = worker.open_conversation(conversation).unwrap().messages;
            messages.into_iter().map(|message| message.text)
        };
        assert_eq!(texts().collect::<Vec<_>>(), ["Hello", "Hi!"]);
        // Answered now: the page no longer offers it.
        assert_eq!(
            worker.retry_reply(conversation, ignore_chunks),
            Err(ErrorCode::Internal)
        );
    }

    #[test]
    fn a_reply_that_was_not_cut_does_not_go_on() {
        let worker = loaded_worker_replying(&["Hi"]);
        let conversation = new_conversation(&worker);
        worker
            .send_message(conversation, "Hello".to_owned(), ignore_chunks)
            .unwrap();

        // The page never offers it.
        assert_eq!(
            worker.continue_reply(conversation, ignore_chunks),
            Err(ErrorCode::Internal)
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
            move |_: ReplyPart, chunk: &str| {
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
            load_error(&worker, some_model_path()),
            ErrorCode::ModelNotFound
        );
        // The failed load does not leave the worker loading.
        assert_eq!(
            load_error(&worker, some_model_path()),
            ErrorCode::ModelNotFound
        );
    }

    /// A worker with two models in its library, the one at
    /// [`some_model_path`] loaded and the other, at [`file_to_import`],
    /// which its engine refuses with `error` before trying to load it.
    fn worker_refusing_another_model(error: InferenceError) -> ChatWorker {
        let engine = FakeEngine::replying(&["Hi"])
            .requiring_a_loaded_model()
            .refusing_to_load(&file_to_import(), error);
        let worker = worker_with(engine, FakeConversationRepository::default());
        worker.load_model(some_model_path()).unwrap();
        worker.import_model(file_to_import()).unwrap();
        worker
    }

    #[test]
    fn a_model_refused_before_it_loads_leaves_the_one_before_replying() {
        let shortage = MemoryShortage {
            needed_bytes: 9_000,
            available_bytes: 4_000,
        };
        let refusal = InferenceError::from(Reason::TooLarge(Some(shortage)));
        let worker = worker_refusing_another_model(refusal);
        let conversation = new_conversation(&worker);

        let failure = worker.load_model(file_to_import()).unwrap_err();

        assert!(failure.model_kept);
        assert_eq!(failure.failure.code, ErrorCode::NotEnoughMemory);
        assert_eq!(failure.failure.needed_bytes, Some(9_000));
        assert_eq!(failure.failure.available_bytes, Some(4_000));
        let sent = worker.send_message(conversation, "Hello".to_owned(), ignore_chunks);
        assert_eq!(sent, Ok(()));
        // The model kept is still in use, and the refused one no longer is.
        assert_eq!(
            worker.remove_model(some_model_path()),
            Err(ErrorCode::ModelLoaded)
        );
        assert_eq!(worker.remove_model(file_to_import()), Ok(()));
    }

    #[test]
    fn a_failed_load_that_leaves_no_model_says_so() {
        let error = InferenceError::EngineFailure("invalid vector subscript".to_owned());
        let worker = worker_with(
            FakeEngine::failing_to_load(error),
            FakeConversationRepository::default(),
        );

        let failure = worker.load_model(some_model_path()).unwrap_err();

        assert!(!failure.model_kept);
        assert_eq!(
            failure.failure.details.as_deref(),
            Some("invalid vector subscript")
        );
        assert_eq!(worker.remove_model(some_model_path()), Ok(()));
    }

    #[test]
    fn a_load_refused_before_the_engine_leaves_the_model_loaded() {
        let worker = loaded_worker_replying(&["Hi"]);

        let failure = worker.load_model(file_to_import()).unwrap_err();

        assert_eq!(failure.failure.code, ErrorCode::ModelNotInLibrary);
        assert!(failure.model_kept);
    }

    #[test]
    fn a_model_that_is_not_in_the_library_is_refused_before_the_engine() {
        let worker = worker_replying(&["Hi"]);

        assert_eq!(
            load_error(&worker, file_to_import()),
            ErrorCode::ModelNotInLibrary
        );
        // Not left loading: the model of the library still loads.
        assert!(worker.load_model(some_model_path()).is_ok());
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
                format: FormatView::Gguf,
                size_bytes: 64,
                added_at: 0,
                missing: false,
                origin: ModelOriginView::Imported,
            }
        );
        assert!(worker.load_model(file_to_import()).is_ok());
        assert_eq!(
            worker.send_message(conversation, "Hi".to_owned(), ignore_chunks),
            Ok(())
        );
    }

    #[test]
    fn importing_a_file_that_is_not_gguf_is_refused_as_unsupported() {
        let worker = worker_replying(&["Hi"]);

        assert_eq!(
            import_error(&worker, not_a_model()),
            ErrorCode::UnsupportedFormat
        );
        assert_eq!(
            load_error(&worker, not_a_model()),
            ErrorCode::ModelNotInLibrary
        );
    }

    #[test]
    fn importing_a_model_that_does_not_chat_says_so_and_does_not_keep_it() {
        let path = PathBuf::from("/home/me/Downloads/embeddings.gguf");
        let header = HeaderFacts {
            architecture: Some("bert".to_owned()),
            ..gguf_chat_header()
        };
        let library = library().with_gguf_model(&path, &header, 64);
        let ports = ports(
            FakeEngine::default(),
            FakeConversationRepository::default(),
            library,
        );
        let worker = ChatWorker::spawn(ports, WorkerEvents::default()).unwrap();

        assert_eq!(import_error(&worker, path.clone()), ErrorCode::NotChatModel);
        assert_eq!(load_error(&worker, path), ErrorCode::ModelNotInLibrary);
    }

    #[test]
    fn importing_a_file_that_does_not_exist_is_not_found() {
        let worker = worker_replying(&["Hi"]);

        assert_eq!(
            import_error(&worker, PathBuf::from("/home/me/gone.gguf")),
            ErrorCode::ModelNotFound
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
    fn when_the_worker_thread_is_gone_every_request_says_so() {
        let (requests, inbox) = mpsc::channel();
        drop(inbox);
        let worker = ChatWorker { requests };
        let id = ConversationId::from_uuid(Uuid::from_u128(1));
        let stopped = Err(ErrorCode::EngineStopped);

        assert_eq!(
            worker.load_model(some_model_path()),
            Err(ErrorCode::EngineStopped.into())
        );
        assert_eq!(
            worker.import_model(file_to_import()).map(|_| ()),
            Err(ErrorCode::EngineStopped.into())
        );
        assert_eq!(
            worker
                .create_conversation(ThinkingChoice::default())
                .map(|_| ()),
            stopped
        );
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
            _on_chunk: &mut OnChunk<'_>,
        ) -> Result<StopReason, InferenceError> {
            panic!("a bug in the engine")
        }
    }

    #[test]
    fn once_the_engine_thread_has_panicked_every_request_says_the_engine_stopped() {
        let (worker, _states) = spawn_with(PanickingEngine, FakeConversationRepository::default());
        let conversation = new_conversation(&worker);
        // Another conversation: the first one may still be answering when
        // the next message comes, the coordinator not knowing yet that the
        // engine has stopped, and a message to it would then be busy.
        let other = new_conversation(&worker);
        let sender = worker.clone();
        let next = worker.clone();

        let first = within_time_limit(move || {
            sender.send_message(conversation, "Hello".to_owned(), ignore_chunks)
        });
        let second =
            within_time_limit(move || next.send_message(other, "Hello".to_owned(), ignore_chunks));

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
            _on_chunk: &mut OnChunk<'_>,
        ) -> Result<StopReason, InferenceError> {
            let _ = self.reading.send(());
            let _ = self.release.recv_timeout(TIME_LIMIT);
            Ok(StopReason::Finished)
        }
    }

    /// A worker driving `engine` and keeping its conversations and its
    /// library in the SQLite file at `path`, as the app does.
    fn worker_on_file(engine: impl InferenceEngine + Send + 'static, path: &Path) -> ChatWorker {
        let ports = ports(
            engine,
            SqliteConversationRepository::open(path).unwrap(),
            SqliteModelLibrary::open(path).unwrap(),
        );
        ChatWorker::spawn(ports, WorkerEvents::default()).unwrap()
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
            sender.send_message(conversation, "Tell me a story".to_owned(), move |_, _| {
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
        assert!(reply.interruption().is_some());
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

    // The library and the downloads.

    fn licence() -> Option<String> {
        Some("apache-2.0".to_owned())
    }

    /// A 4,000-byte file of the catalogue.
    fn remote_file() -> RemoteFile {
        RemoteFile {
            repository: RepositoryId::new("Qwen/Qwen2.5-0.5B-Instruct-GGUF").unwrap(),
            file: ModelFile::new(
                "qwen2.5-0.5b-instruct-q4_k_m.gguf",
                4_000,
                Sha256::from_hex(&"ab".repeat(32)).unwrap(),
            )
            .unwrap(),
        }
    }

    /// The model made of [`remote_file`] alone.
    fn remote_package() -> RemotePackage {
        let file = remote_file();
        RemotePackage {
            repository: file.repository,
            package: ModelPackage::new(ModelFormat::Gguf, vec![file.file]).unwrap(),
        }
    }

    fn key() -> DownloadKey {
        DownloadKey::of(&remote_package())
    }

    /// A fake downloader fetching 1,000 bytes at a time.
    fn fake_downloader() -> FakeModelDownloader {
        FakeModelDownloader::default().in_steps_of(1_000)
    }

    /// A downloader that waits, after writing each piece of a file and
    /// before reporting it, until the test lets it through: a download
    /// stays in progress as long as the test wants. Once the test drops
    /// its end of the gate, every piece goes through.
    #[derive(Clone)]
    struct GatedDownloader {
        inner: FakeModelDownloader,
        gate: Arc<Mutex<Receiver<()>>>,
        /// Tells the test the bytes written each time the download stops
        /// at the gate.
        waiting: Sender<u64>,
    }

    impl GatedDownloader {
        /// The downloader, and the test's end of its gate.
        fn new(inner: FakeModelDownloader) -> (Self, Gate) {
            let (open, gate) = mpsc::channel();
            let (waiting_sender, waiting) = mpsc::channel();
            let downloader = Self {
                inner,
                gate: Arc::new(Mutex::new(gate)),
                waiting: waiting_sender,
            };
            (downloader, Gate { open, waiting })
        }
    }

    /// The test's end of a [`GatedDownloader`]'s gate. Dropping it lets
    /// every piece through.
    struct Gate {
        open: Sender<()>,
        waiting: Receiver<u64>,
    }

    impl Gate {
        /// Lets the piece the download waits with through.
        fn let_through(&self) {
            self.open.send(()).unwrap();
        }

        /// Waits, at most [`TIME_LIMIT`] per stop, until the download
        /// stops at the gate with `bytes` of its file written: it has then
        /// looked at its signal after every piece before. Seeing their
        /// progress in the window does not tell that much.
        fn wait_at(&self, bytes: u64) {
            while self.waiting.recv_timeout(TIME_LIMIT).unwrap() != bytes {}
        }
    }

    impl ModelDownloader for GatedDownloader {
        fn available_space(&self) -> Result<u64, DownloadError> {
            self.inner.available_space()
        }

        fn bytes_on_disk(&self, file: &RemoteFile) -> Result<u64, DownloadError> {
            self.inner.bytes_on_disk(file)
        }

        fn download(
            &mut self,
            file: &RemoteFile,
            listener: &mut dyn DownloadListener,
        ) -> Result<DownloadOutcome, DownloadError> {
            let gate = Arc::clone(&self.gate);
            let waiting = self.waiting.clone();
            self.inner
                .download(file, &mut |progress: DownloadProgress| {
                    // Fails only once the test no longer listens.
                    let _ = waiting.send(progress.downloaded_bytes());
                    // A gate left shut for too long ends the wait: the test has
                    // failed, and should not hang.
                    let _ = gate.lock().unwrap().recv_timeout(TIME_LIMIT);
                    listener.on_progress(progress)
                })
        }

        fn discard(&mut self, file: &RemoteFile) -> Result<(), DownloadError> {
            self.inner.discard(file)
        }

        fn discard_partials_written_before(
            &mut self,
            cutoff: Timestamp,
        ) -> Result<Vec<PathBuf>, DownloadError> {
            self.inner.discard_partials_written_before(cutoff)
        }
    }

    /// A downloader whose first download panics, as a bug in it would;
    /// the downloads after it go through `inner`.
    #[derive(Clone)]
    struct PanickingOnce {
        inner: FakeModelDownloader,
        panicked: Arc<AtomicBool>,
    }

    impl ModelDownloader for PanickingOnce {
        fn available_space(&self) -> Result<u64, DownloadError> {
            self.inner.available_space()
        }

        fn bytes_on_disk(&self, file: &RemoteFile) -> Result<u64, DownloadError> {
            self.inner.bytes_on_disk(file)
        }

        fn download(
            &mut self,
            file: &RemoteFile,
            listener: &mut dyn DownloadListener,
        ) -> Result<DownloadOutcome, DownloadError> {
            if !self.panicked.swap(true, Ordering::SeqCst) {
                panic!("a bug in the downloader");
            }
            self.inner.download(file, listener)
        }

        fn discard(&mut self, file: &RemoteFile) -> Result<(), DownloadError> {
            self.inner.discard(file)
        }

        fn discard_partials_written_before(
            &mut self,
            cutoff: Timestamp,
        ) -> Result<Vec<PathBuf>, DownloadError> {
            self.inner.discard_partials_written_before(cutoff)
        }
    }

    /// What a downloading worker tells the test.
    struct Heard {
        /// Each list of downloads pushed.
        downloads: Receiver<Vec<DownloadView>>,
        /// Each time a download added a model to the library.
        library: Receiver<()>,
    }

    /// A worker, loaded with [`some_model_path`], that downloads through
    /// `downloader`, and what it tells the test.
    fn downloading_worker(
        downloader: impl ModelDownloader + Clone + Send + 'static,
    ) -> (ChatWorker, Heard) {
        downloading_worker_keeping(downloader, FakeDownloadList::default())
    }

    /// The same, keeping its downloads in `list`, which may hold some
    /// already, as an earlier run of the app left them.
    fn downloading_worker_keeping(
        downloader: impl ModelDownloader + Clone + Send + 'static,
        list: FakeDownloadList,
    ) -> (ChatWorker, Heard) {
        let (downloads_sender, downloads) = mpsc::channel();
        let (library_sender, library_changes) = mpsc::channel();
        let events = WorkerEvents {
            on_downloads: Box::new(move |list| {
                let _ = downloads_sender.send(list);
            }),
            on_library: Box::new(move || {
                let _ = library_sender.send(());
            }),
            ..WorkerEvents::default()
        };
        let ports = WorkerPorts {
            download_list: Box::new(list),
            ..ports_downloading_with(
                FakeEngine::replying(&["Hi"]),
                FakeConversationRepository::default(),
                library(),
                downloader,
            )
        };
        let worker = ChatWorker::spawn(ports, events).unwrap();
        worker.load_model(some_model_path()).unwrap();
        let heard = Heard {
            downloads,
            library: library_changes,
        };
        (worker, heard)
    }

    /// Waits until a list of downloads pushed meets `wanted`, at most
    /// [`TIME_LIMIT`], and gives it.
    fn wait_for_downloads(
        heard: &Heard,
        wanted: impl Fn(&[DownloadView]) -> bool,
    ) -> Vec<DownloadView> {
        loop {
            match heard.downloads.recv_timeout(TIME_LIMIT) {
                Ok(list) if wanted(&list) => return list,
                Ok(_) => {}
                Err(error) => panic!("the downloads never got there: {error}"),
            }
        }
    }

    /// Whether `list` holds only the download of [`remote_file`], in
    /// `state`, with `bytes` downloaded when given.
    fn only(list: &[DownloadView], state: DownloadStateView, bytes: Option<u64>) -> bool {
        matches!(list, [download] if download.state == state
            && bytes.is_none_or(|bytes| download.downloaded_bytes == bytes))
    }

    /// Waits until `condition` holds, at most [`TIME_LIMIT`].
    fn eventually(condition: impl Fn() -> bool) {
        let start = std::time::Instant::now();
        while !condition() {
            assert!(start.elapsed() < TIME_LIMIT, "the condition never held");
            thread::sleep(Duration::from_millis(5));
        }
    }

    fn start_download(worker: &ChatWorker) {
        worker.start_download(remote_package(), licence()).unwrap();
    }

    /// The download of [`remote_file`], as the list of downloads keeps it.
    fn saved() -> SavedDownload {
        SavedDownload {
            package: remote_package(),
            licence: licence(),
        }
    }

    #[test]
    fn the_library_is_listed_with_each_model() {
        let (worker, _) = downloading_worker(fake_downloader());

        let models = worker.list_models().unwrap();

        let paths: Vec<_> = models.iter().map(|model| model.path.as_str()).collect();
        assert_eq!(paths, ["/models/tiny.gguf"]);
    }

    #[test]
    fn a_model_leaves_the_library_unless_it_is_the_one_loaded() {
        let (worker, _) = downloading_worker(fake_downloader());
        worker.import_model(file_to_import()).unwrap();

        let loaded = worker.remove_model(some_model_path());
        let other = worker.remove_model(file_to_import());

        assert_eq!(loaded, Err(ErrorCode::ModelLoaded));
        assert_eq!(other, Ok(()));
        let paths: Vec<_> = worker
            .list_models()
            .unwrap()
            .into_iter()
            .map(|model| model.path)
            .collect();
        assert_eq!(paths, ["/models/tiny.gguf"]);
    }

    #[test]
    fn a_download_runs_beside_the_chat_and_its_model_enters_the_library() {
        let (worker, heard) = downloading_worker(fake_downloader());

        start_download(&worker);

        heard.library.recv_timeout(TIME_LIMIT).unwrap();
        let models = worker.list_models().unwrap();
        assert_eq!(models.len(), 2, "{models:?}");
        assert_eq!(
            models[1].origin,
            ModelOriginView::Downloaded {
                repository: "Qwen/Qwen2.5-0.5B-Instruct-GGUF".to_owned(),
                file: "qwen2.5-0.5b-instruct-q4_k_m.gguf".to_owned(),
                licence: licence(),
            }
        );
        assert_eq!(worker.list_downloads(), Ok(vec![]));
        wait_for_downloads(&heard, <[DownloadView]>::is_empty);
    }

    #[test]
    fn the_downloads_are_pushed_with_their_progress_and_answered_meanwhile() {
        let (downloader, gate) = GatedDownloader::new(fake_downloader());
        let (worker, heard) = downloading_worker(downloader);

        start_download(&worker);
        gate.let_through();

        let list = wait_for_downloads(&heard, |list| {
            only(list, DownloadStateView::Downloading, Some(1_000))
        });
        assert_eq!(list[0].size_bytes, 4_000);
        assert_eq!(list[0].licence, licence());
        let listed = within_time_limit({
            let worker = worker.clone();
            move || worker.list_downloads()
        });
        assert_eq!(listed.unwrap().map(|list| list.len()), Ok(1));
        drop(gate);
        heard.library.recv_timeout(TIME_LIMIT).unwrap();
    }

    #[test]
    fn a_paused_download_keeps_its_bytes_and_continues_from_them_once_resumed() {
        let disk = fake_downloader();
        let (downloader, gate) = GatedDownloader::new(disk.clone());
        let (worker, heard) = downloading_worker(downloader);
        start_download(&worker);
        gate.let_through();
        wait_for_downloads(&heard, |list| {
            only(list, DownloadStateView::Downloading, Some(1_000))
        });
        gate.wait_at(2_000);

        worker.pause_download(key()).unwrap();
        gate.let_through();
        wait_for_downloads(&heard, |list| {
            only(list, DownloadStateView::Paused, Some(2_000))
        });
        assert_eq!(disk.bytes_on_disk(&remote_file()), Ok(2_000));

        worker.resume_download(key()).unwrap();
        drop(gate);
        heard.library.recv_timeout(TIME_LIMIT).unwrap();
        assert_eq!(disk.download_calls()[1].from_byte, 2_000);
    }

    #[test]
    fn a_cancelled_download_leaves_the_list_and_its_bytes_are_deleted() {
        let disk = fake_downloader();
        let (downloader, gate) = GatedDownloader::new(disk.clone());
        let (worker, heard) = downloading_worker(downloader);
        start_download(&worker);
        gate.let_through();
        wait_for_downloads(&heard, |list| {
            only(list, DownloadStateView::Downloading, Some(1_000))
        });

        worker.cancel_download(key()).unwrap();
        drop(gate);

        wait_for_downloads(&heard, <[DownloadView]>::is_empty);
        eventually(|| disk.bytes_on_disk(&remote_file()) == Ok(0));
        assert!(heard.library.try_recv().is_err());
    }

    #[test]
    fn cancelling_a_paused_download_deletes_its_bytes() {
        let disk = fake_downloader();
        let (downloader, gate) = GatedDownloader::new(disk.clone());
        let (worker, heard) = downloading_worker(downloader);
        start_download(&worker);
        gate.let_through();
        gate.wait_at(2_000);
        worker.pause_download(key()).unwrap();
        gate.let_through();
        wait_for_downloads(&heard, |list| {
            only(list, DownloadStateView::Paused, Some(2_000))
        });

        // The transfer may still be ending: whether it or the coordinator
        // deletes the bytes, they go.
        worker.cancel_download(key()).unwrap();

        assert_eq!(worker.list_downloads(), Ok(vec![]));
        eventually(|| disk.bytes_on_disk(&remote_file()) == Ok(0));
    }

    #[test]
    fn a_download_without_room_on_disk_fails_with_the_numbers_to_show() {
        let (worker, heard) = downloading_worker(fake_downloader().with_available_space(1_000));

        start_download(&worker);

        let list = wait_for_downloads(&heard, |list| only(list, DownloadStateView::Failed, None));
        let failure = list[0].failure.clone().unwrap();
        assert_eq!(failure.code, ErrorCode::NotEnoughDiskSpace);
        assert_eq!(failure.needed_bytes, Some(4_000));
        assert_eq!(failure.available_bytes, Some(1_000));
    }

    #[test]
    fn a_download_whose_first_bytes_show_a_model_libria_cannot_run_is_refused_and_not_kept() {
        let unreadable = FileHeader::Read(HeaderFacts {
            tensor_types: vec![142],
            ..gguf_chat_header()
        });
        let downloader = fake_downloader().serving_header(&remote_file(), unreadable);
        let list = FakeDownloadList::default();
        let (worker, heard) = downloading_worker_keeping(downloader.clone(), list.clone());

        start_download(&worker);

        let refused = wait_for_downloads(&heard, |list| {
            only(list, DownloadStateView::Refused, Some(0))
        });
        let reason = refused[0].refusal.clone().unwrap();
        assert_eq!(reason.code, ErrorCode::UnsupportedQuantization);
        assert_eq!(reason.name.as_deref(), Some("142"));
        assert_eq!(downloader.bytes_on_disk(&remote_file()), Ok(0));
        eventually(|| list.load() == Ok(vec![]));
        worker.cancel_download(key()).unwrap();
        assert_eq!(worker.list_downloads(), Ok(vec![]));
    }

    #[test]
    fn a_download_larger_than_the_memory_of_the_computer_is_refused() {
        let header = FileHeader::Read(gguf_chat_header());
        let downloader = fake_downloader().serving_header(&remote_file(), header);
        let (downloads_sender, downloads) = mpsc::channel();
        let ports = WorkerPorts {
            memory: Box::new(FakeSystemMemory::with_available(2_000)),
            ..ports_downloading_with(
                FakeEngine::replying(&["Hi"]),
                FakeConversationRepository::default(),
                library(),
                downloader,
            )
        };
        let events = WorkerEvents {
            on_downloads: Box::new(move |list| {
                let _ = downloads_sender.send(list);
            }),
            ..WorkerEvents::default()
        };
        let worker = ChatWorker::spawn(ports, events).unwrap();
        let heard = Heard {
            downloads,
            library: mpsc::channel().1,
        };

        start_download(&worker);

        let refused = wait_for_downloads(&heard, |list| {
            only(list, DownloadStateView::Refused, Some(0))
        });
        let reason = refused[0].refusal.clone().unwrap();
        assert_eq!(reason.code, ErrorCode::NotEnoughMemory);
        assert_eq!(reason.available_bytes, Some(2_000));
    }

    #[test]
    fn a_download_whose_transfer_panics_fails_and_the_downloads_go_on() {
        let downloader = PanickingOnce {
            inner: fake_downloader(),
            panicked: Arc::default(),
        };
        let (worker, heard) = downloading_worker(downloader);

        start_download(&worker);

        let list = wait_for_downloads(&heard, |list| only(list, DownloadStateView::Failed, None));
        let failure = list[0].failure.clone().unwrap();
        assert_eq!(failure.code, ErrorCode::Internal);
        worker.resume_download(key()).unwrap();
        heard.library.recv_timeout(TIME_LIMIT).unwrap();
    }

    #[test]
    fn pausing_resuming_or_cancelling_a_download_not_asked_for_does_nothing() {
        let (worker, _) = downloading_worker(fake_downloader());

        assert_eq!(worker.pause_download(key()), Ok(()));
        assert_eq!(worker.resume_download(key()), Ok(()));
        assert_eq!(worker.cancel_download(key()), Ok(()));
        assert_eq!(worker.list_downloads(), Ok(vec![]));
    }

    #[test]
    fn a_download_is_kept_for_the_next_start_until_it_ends() {
        let list = FakeDownloadList::default();
        let (downloader, gate) = GatedDownloader::new(fake_downloader());
        let (worker, heard) = downloading_worker_keeping(downloader, list.clone());

        start_download(&worker);
        gate.let_through();
        wait_for_downloads(&heard, |list| {
            only(list, DownloadStateView::Downloading, Some(1_000))
        });

        assert_eq!(list.load(), Ok(vec![saved()]));
        drop(gate);
        heard.library.recv_timeout(TIME_LIMIT).unwrap();
        eventually(|| list.load() == Ok(vec![]));
    }

    #[test]
    fn the_downloads_kept_come_back_paused_and_go_online_only_once_resumed() {
        let disk = fake_downloader().with_partial_file(&remote_file(), 1_000);
        let list = FakeDownloadList::holding(&[saved()]);

        let (worker, heard) = downloading_worker_keeping(disk.clone(), list);

        let restored = worker.list_downloads().unwrap();
        assert!(
            only(&restored, DownloadStateView::Paused, Some(1_000)),
            "{restored:?}"
        );
        assert_eq!(restored[0].licence, licence());
        assert_eq!(disk.download_calls(), []);
        worker.resume_download(key()).unwrap();
        heard.library.recv_timeout(TIME_LIMIT).unwrap();
        assert_eq!(disk.download_calls()[0].from_byte, 1_000);
    }

    #[test]
    fn closing_the_app_mid_download_keeps_its_bytes_for_the_next_start() {
        let disk = fake_downloader();
        let list = FakeDownloadList::default();
        let (downloader, gate) = GatedDownloader::new(disk.clone());
        let (worker, heard) = downloading_worker_keeping(downloader, list.clone());
        start_download(&worker);
        gate.let_through();
        wait_for_downloads(&heard, |list| {
            only(list, DownloadStateView::Downloading, Some(1_000))
        });
        gate.wait_at(2_000);

        // The transfer is stuck behind its gate: closing does not wait for it.
        let outcome = worker.shut_down(TIME_LIMIT);

        assert_eq!(outcome, Shutdown::Complete);
        // The second piece is written; the transfer waits to report it.
        assert_eq!(disk.bytes_on_disk(&remote_file()), Ok(2_000));
        let (next_run, heard) = downloading_worker_keeping(disk.clone(), list);
        let restored = next_run.list_downloads().unwrap();
        assert!(
            only(&restored, DownloadStateView::Paused, Some(2_000)),
            "{restored:?}"
        );
        next_run.resume_download(key()).unwrap();
        heard.library.recv_timeout(TIME_LIMIT).unwrap();
        // Keeps the first run's transfer behind its gate until now.
        drop(gate);
    }
}
