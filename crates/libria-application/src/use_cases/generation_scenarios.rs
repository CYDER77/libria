//! Several conversations sharing one model, seen from the user's side. The
//! steps that the desktop app runs on two threads (the engine's and the
//! one that keeps the books) are called here one after the other, on one
//! thread, with fakes.

use libria_domain::{
    ConversationId, Message, ModelDescriptor, ModelFormat, ReplyChoices, Role, ThinkingChoice,
};

use crate::ApplicationError;
use crate::fakes::{
    FakeClock, FakeConversationRepository, FakeEngine, FakeIdGenerator, FakeReplyListener,
};
use crate::ports::{ConversationRepository, InferenceEngine, RepositoryError};
use crate::queue::{GenerationQueue, GenerationState, StateChange};
use crate::use_cases::{
    ReplyJob, create_conversation, delete_conversation, finish_reply, rename_conversation,
    start_next_reply, submit_message, write_reply,
};

use GenerationState::{Generating, Idle, Queued};

/// The app's ports and queue, the way the desktop worker holds them.
struct App {
    queue: GenerationQueue<FakeReplyListener>,
    engine: FakeEngine,
    repository: FakeConversationRepository,
    clock: FakeClock,
    ids: FakeIdGenerator,
}

impl App {
    fn new(engine: FakeEngine) -> Self {
        Self {
            queue: GenerationQueue::new(),
            engine,
            repository: FakeConversationRepository::default(),
            clock: FakeClock::default(),
            ids: FakeIdGenerator::default(),
        }
    }

    fn new_conversation(&mut self) -> ConversationId {
        create_conversation(
            &mut self.repository,
            &self.clock,
            &mut self.ids,
            ThinkingChoice::default(),
        )
        .unwrap()
        .id()
    }

    /// The user sends `text` in conversation `id`; returns what its
    /// listener hears.
    fn send(&mut self, id: ConversationId, text: &str) -> FakeReplyListener {
        let listener = FakeReplyListener::default();
        submit_message(
            &mut self.queue,
            &mut self.repository,
            &self.clock,
            id,
            text,
            listener.clone(),
        );
        listener
    }

    fn start(&mut self) -> Option<ReplyJob<FakeReplyListener>> {
        start_next_reply(&mut self.queue, &self.repository, ReplyChoices::default())
    }

    fn write_and_finish(&mut self, job: ReplyJob<FakeReplyListener>) {
        let reply = write_reply(&mut self.engine, job);
        finish_reply(&mut self.queue, &mut self.repository, &self.clock, reply);
    }

    /// Has every reply asked for written, one after the other.
    fn run_all(&mut self) {
        while let Some(job) = self.start() {
            self.write_and_finish(job);
        }
    }

    /// The last message of each prompt the engine was given, oldest first.
    fn prompts_answered(&self) -> Vec<String> {
        self.engine
            .generate_calls()
            .iter()
            .filter_map(|call| call.messages.last())
            .map(|message| message.text().to_owned())
            .collect()
    }

    fn messages(&self, id: ConversationId) -> Vec<Message> {
        self.repository.load(id).unwrap().messages().to_vec()
    }
}

fn user(text: &str) -> Message {
    Message::new(Role::User, text).unwrap()
}

fn assistant(text: &str) -> Message {
    Message::new(Role::Assistant, text).unwrap()
}

fn change(conversation: ConversationId, state: GenerationState) -> StateChange {
    StateChange {
        conversation,
        state,
    }
}

#[test]
fn replies_are_written_one_at_a_time_in_the_order_they_were_asked_for() {
    let mut app = App::new(FakeEngine::replying(&["Hi"]));
    let [a, b, c] = [(); 3].map(|()| app.new_conversation());
    app.send(b, "To B");
    app.send(a, "To A");
    app.send(c, "To C");

    let first = app.start().unwrap();
    let while_b_is_written = app.start();
    app.write_and_finish(first);
    app.run_all();

    assert!(while_b_is_written.is_none());
    assert_eq!(app.prompts_answered(), ["To B", "To A", "To C"]);
}

#[test]
fn each_conversation_shows_whether_it_is_idle_queued_or_generating() {
    let mut app = App::new(FakeEngine::replying(&["Hi"]));
    let [a, b, c] = [(); 3].map(|()| app.new_conversation());
    app.send(a, "To A");
    app.send(b, "To B");

    let job = app.start().unwrap();
    let while_a_is_written = [a, b, c].map(|id| app.queue.state(id));
    app.write_and_finish(job);
    let once_a_is_done = [a, b, c].map(|id| app.queue.state(id));

    assert_eq!(while_a_is_written, [Generating, Queued, Idle]);
    assert_eq!(once_a_is_done, [Idle, Queued, Idle]);
}

#[test]
fn every_change_of_state_is_reported_in_order() {
    let mut app = App::new(FakeEngine::replying(&["Hi"]));
    let [a, b] = [(); 2].map(|()| app.new_conversation());
    app.send(a, "To A");
    app.send(b, "To B");

    app.run_all();

    assert_eq!(
        app.queue.take_state_changes(),
        [
            change(a, Queued),
            change(b, Queued),
            change(a, Generating),
            change(a, Idle),
            change(b, Generating),
            change(b, Idle),
        ]
    );
}

#[test]
fn chunks_only_reach_the_conversation_that_asked_for_them() {
    let mut app = App::new(FakeEngine::echoing());
    let [a, b] = [(); 2].map(|()| app.new_conversation());
    let to_a = app.send(a, "Hello from A");
    let to_b = app.send(b, "Hi from B");

    app.run_all();

    assert_eq!(to_a.chunks(), ["Hello ", "from ", "A"]);
    assert_eq!(to_b.chunks(), ["Hi ", "from ", "B"]);
    assert_eq!(app.messages(a)[1], assistant("Hello from A"));
    assert_eq!(app.messages(b)[1], assistant("Hi from B"));
}

#[test]
fn a_reply_cancelled_before_it_starts_never_reaches_the_engine_and_the_others_run() {
    let mut app = App::new(FakeEngine::replying(&["Hi"]));
    let [a, b, c] = [(); 3].map(|()| app.new_conversation());
    let to_a = app.send(a, "To A");
    let to_b = app.send(b, "To B");
    let to_c = app.send(c, "To C");
    let job = app.start().unwrap();

    app.queue.cancel(b);
    app.write_and_finish(job);
    app.run_all();

    assert_eq!(app.prompts_answered(), ["To A", "To C"]);
    assert_eq!(to_b.end(), Some(Ok(())));
    assert!(to_b.chunks().is_empty());
    // The message stays, without a reply, as after a stop before any word.
    assert_eq!(app.messages(b), [user("To B")]);
    for (id, listener) in [(a, to_a), (c, to_c)] {
        assert_eq!(listener.chunks(), ["Hi"]);
        assert_eq!(app.messages(id)[1], assistant("Hi"));
    }
}

#[test]
fn stopping_the_reply_being_written_leaves_the_next_one_whole() {
    let mut app = App::new(FakeEngine::echoing());
    let [a, b] = [(); 2].map(|()| app.new_conversation());
    let to_a = app.send(a, "Tell me a story");
    let to_b = app.send(b, "Tell me a joke");
    let job = app.start().unwrap();

    app.queue.cancel(a);
    app.write_and_finish(job);
    app.run_all();

    assert_eq!(to_a.end(), Some(Ok(())));
    assert_eq!(app.messages(a), [user("Tell me a story")]);
    assert_eq!(to_b.chunks(), ["Tell ", "me ", "a ", "joke"]);
    assert_eq!(app.messages(b)[1], assistant("Tell me a joke"));
}

#[test]
fn a_conversation_can_ask_again_once_its_reply_has_ended() {
    let mut app = App::new(FakeEngine::replying(&["Hi"]));
    let a = app.new_conversation();
    app.send(a, "Hello");
    app.run_all();

    let again = app.send(a, "Again");
    app.run_all();

    assert_eq!(again.end(), Some(Ok(())));
    assert_eq!(app.messages(a).len(), 4);
}

#[test]
fn the_model_cannot_change_while_a_reply_waits_or_is_written() {
    let mut app = App::new(FakeEngine::replying(&["Hi"]));
    let a = app.new_conversation();
    app.send(a, "Hello");

    let while_waiting = app.queue.begin_model_load();
    let job = app.start().unwrap();
    let while_written = app.queue.begin_model_load();
    app.write_and_finish(job);
    let once_done = app.queue.begin_model_load();

    assert_eq!(while_waiting, Err(ApplicationError::ModelInUse));
    assert_eq!(while_written, Err(ApplicationError::ModelInUse));
    assert_eq!(once_done, Ok(()));
}

#[test]
fn a_reply_asked_for_while_a_model_loads_is_written_by_that_model() {
    let mut app = App::new(FakeEngine::replying(&["Hi"]));
    let a = app.new_conversation();
    let model = ModelDescriptor::new("Tiny", "/models/tiny.gguf", ModelFormat::Gguf).unwrap();
    app.queue.begin_model_load().unwrap();

    app.send(a, "Hello");
    let during_the_load = app.start();
    app.engine.load_model(&model).unwrap();
    app.queue.end_model_load();
    app.run_all();

    assert!(during_the_load.is_none());
    let stored = app.repository.load(a).unwrap();
    assert_eq!(stored.last_model_name(), Some("Tiny"));
    assert_eq!(stored.messages()[1], assistant("Hi"));
}

#[test]
fn renaming_a_conversation_while_its_reply_is_written_keeps_both() {
    let mut app = App::new(FakeEngine::replying(&["Hi"]));
    let a = app.new_conversation();
    app.send(a, "Hello");
    let job = app.start().unwrap();

    rename_conversation(&mut app.repository, a, "Greetings").unwrap();
    app.write_and_finish(job);

    let stored = app.repository.load(a).unwrap();
    assert_eq!(
        stored.title().map(|title| title.as_str()),
        Some("Greetings")
    );
    assert_eq!(stored.messages(), [user("Hello"), assistant("Hi")]);
}

#[test]
fn deleting_a_conversation_while_its_reply_is_written_drops_the_reply() {
    let mut app = App::new(FakeEngine::replying(&["Hi"]));
    let [a, b] = [(); 2].map(|()| app.new_conversation());
    let to_a = app.send(a, "To A");
    let to_b = app.send(b, "To B");
    let job = app.start().unwrap();
    let reply = write_reply(&mut app.engine, job);

    delete_conversation(&mut app.repository, &mut app.queue, a).unwrap();
    finish_reply(&mut app.queue, &mut app.repository, &app.clock, reply);
    app.run_all();

    // The reply did not bring the conversation back.
    assert_eq!(app.repository.load(a), Err(RepositoryError::NotFound));
    assert_eq!(to_a.end(), Some(Ok(())));
    assert_eq!(to_b.chunks(), ["Hi"]);
}

#[test]
fn deleting_a_conversation_whose_reply_waits_withdraws_it() {
    let mut app = App::new(FakeEngine::replying(&["Hi"]));
    let [a, b] = [(); 2].map(|()| app.new_conversation());
    app.send(a, "To A");
    let to_b = app.send(b, "To B");
    let job = app.start().unwrap();

    delete_conversation(&mut app.repository, &mut app.queue, b).unwrap();
    app.write_and_finish(job);
    app.run_all();

    assert_eq!(to_b.end(), Some(Ok(())));
    assert_eq!(app.prompts_answered(), ["To A"]);
}
