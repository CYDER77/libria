use libria_domain::{
    ContextUse, Conversation, ConversationId, DomainError, GenerationParams, Interruption, Message,
    ModelDescriptor, Reply, ReplyChoices, ReplyPart, Role, ThinkingChoice, Timestamp,
};

use crate::ApplicationError;
use crate::ports::{
    Clock, ConversationRepository, InferenceEngine, InferenceError, NextStep, ReplyListener,
    RepositoryError, StopReason,
};
use crate::queue::{GenerationQueue, StopSignal, Turn};

/// A reply whose turn has come: everything the engine needs to write it,
/// and the listener waiting for it. Made by [`start_next_reply`], to be
/// written by [`write_reply`] wherever the engine lives.
#[derive(Debug)]
pub struct ReplyJob<L> {
    conversation: ConversationId,
    turn: Turn,
    prompt: Vec<Message>,
    choices: ReplyChoices,
    thinking: ThinkingChoice,
    stop: StopSignal,
    end_reasoning: StopSignal,
    listener: L,
}

/// A reply the engine has written, or stopped writing, on its way to be
/// recorded by [`finish_reply`].
#[derive(Debug)]
pub struct WrittenReply<L> {
    written: Written,
    listener: L,
}

/// What the engine did, without the listener.
#[derive(Debug)]
struct Written {
    conversation: ConversationId,
    turn: Turn,
    /// The model that wrote the reply, if one was loaded.
    model: Option<ModelDescriptor>,
    reply: Reply,
    /// What cut the reply, if anything did.
    outcome: Result<Option<Interruption>, InferenceError>,
}

/// Use case, first step of a reply: takes the next reply off `queue`, unless
/// one is being written or a model is loading, and reads its conversation
/// for the engine. `choices` are what the user chose for every reply; whether
/// the model may think is the conversation's own choice. A conversation that cannot be
/// read is skipped: its listener hears why, and the next one gets its turn.
pub fn start_next_reply<L: ReplyListener>(
    queue: &mut GenerationQueue<L>,
    repository: &dyn ConversationRepository,
    choices: ReplyChoices,
) -> Option<ReplyJob<L>> {
    while let Some(started) = queue.start_next() {
        match repository.load(started.conversation) {
            Ok(conversation) => {
                return Some(ReplyJob {
                    conversation: started.conversation,
                    turn: started.turn,
                    prompt: prompt(&conversation, started.turn),
                    choices,
                    thinking: conversation.thinking(),
                    stop: started.stop,
                    end_reasoning: started.end_reasoning,
                    listener: started.listener,
                });
            }
            Err(error) => {
                queue.finish(started.conversation);
                started.listener.on_end(Err(error.into()));
            }
        }
    }
    None
}

/// Use case, second step of a reply: has the engine write it, handing each
/// piece to the job's listener as soon as it exists. Stops after the piece
/// being handed over once the job's stop signal is raised, and does not
/// start at all when it was raised before; asked to end its reasoning, the
/// model answers with what it has thought, if it can.
///
/// The reply is as long as suits the model's context window, unless the user
/// chose its length. The listener hears how much of that window the
/// conversation takes, before the reply and after it. Touches nothing but
/// the engine, so it can run on the engine's own thread.
pub fn write_reply<L: ReplyListener>(
    engine: &mut dyn InferenceEngine,
    job: ReplyJob<L>,
) -> WrittenReply<L> {
    let ReplyJob {
        conversation,
        turn,
        prompt,
        choices,
        thinking,
        stop,
        end_reasoning,
        mut listener,
    } = job;
    let params = GenerationParams {
        temperature: choices.temperature,
        top_p: choices.top_p,
        max_tokens: match engine.settings() {
            Some(settings) => settings.reply_tokens(&choices),
            None => choices.max_tokens.unwrap_or_default(),
        },
        seed: choices.seed,
        thinking,
    };
    let model = engine.loaded_model().cloned();
    let mut reply = Reply::default();
    // Stopped before it started: not worth having the model read the
    // whole conversation for nothing.
    let stopped = if stop.is_raised() {
        Ok(StopReason::Cancelled)
    } else {
        tell_context(engine, &prompt, params, &mut listener);
        engine.generate(&prompt, params, &mut |part, chunk| {
            reply.add(part, chunk);
            listener.on_chunk(part, chunk);
            // Checked after the chunk is handed over, so a stopped reply
            // keeps exactly the text its listener heard.
            if stop.is_raised() {
                NextStep::Stop
            } else if part == ReplyPart::Reasoning && end_reasoning.is_raised() {
                NextStep::EndReasoning
            } else {
                NextStep::GoOn
            }
        })
    };
    if stopped.is_ok()
        && let Some(prompt) = next_prompt(prompt, turn, &reply)
    {
        tell_context(engine, &prompt, params, &mut listener);
    }
    let outcome = stopped.map(|reason| match reason {
        StopReason::Finished => None,
        StopReason::Cancelled => Some(Interruption::Stopped),
        StopReason::MaxTokens => Some(Interruption::MaxTokens(params.max_tokens.value())),
        StopReason::FullContext(tokens) => Some(Interruption::FullContext(tokens)),
    });
    WrittenReply {
        written: Written {
            conversation,
            turn,
            model,
            reply,
            outcome,
        },
        listener,
    }
}

/// Tells `listener` how much of the context window the model reads
/// `messages` in, when the engine can say. A failure to count is no failure
/// of the reply: the user only misses a warning.
fn tell_context<L: ReplyListener>(
    engine: &mut dyn InferenceEngine,
    messages: &[Message],
    params: GenerationParams,
    listener: &mut L,
) {
    let Some(settings) = engine.settings() else {
        return;
    };
    if let Ok(tokens) = engine.count_tokens(messages, params) {
        listener.on_context(ContextUse {
            tokens,
            window: settings.context_tokens,
            longest_reply: params.max_tokens,
        });
    }
}

/// What the model would read if the user wrote again after `reply`, the
/// answer to `prompt`; `None` when there is no answer to read.
///
/// Counted with a next message, however short, because many chat templates
/// then drop the reasoning of the replies before it.
fn next_prompt(mut prompt: Vec<Message>, turn: Turn, reply: &Reply) -> Option<Vec<Message>> {
    if reply.answer.trim().is_empty() {
        return None;
    }
    let mut whole = Reply::default();
    if turn == Turn::Continuation
        && let Some(cut) = prompt.pop()
    {
        whole.add(ReplyPart::Reasoning, cut.reasoning().unwrap_or_default());
        whole.add(ReplyPart::Answer, cut.text());
    }
    whole.add(ReplyPart::Reasoning, &reply.reasoning);
    whole.add(ReplyPart::Answer, &reply.answer);
    prompt.push(Message::reply(whole, None).ok()?);
    prompt.push(Message::new(Role::User, "…").ok()?);
    Some(prompt)
}

/// Use case, last step of a reply: frees `queue` for the next one, appends
/// the reply to its conversation and saves it, then tells the listener how
/// the request ended.
///
/// The conversation is read again first, so whatever changed while the
/// reply was written (a new title) is kept. A reply stopped, or cut by a
/// limit or an engine error, keeps its text so far as an interrupted reply,
/// which says why; either way the conversation ends ready for the next
/// message. When the reply
/// fails and cannot be saved either, the reply's failure is reported: it is
/// the one the user waits to hear about. When the conversation was deleted
/// meanwhile, the reply is dropped.
pub fn finish_reply<L: ReplyListener>(
    queue: &mut GenerationQueue<L>,
    repository: &mut dyn ConversationRepository,
    clock: &dyn Clock,
    reply: WrittenReply<L>,
) {
    let WrittenReply { written, listener } = reply;
    queue.finish(written.conversation);
    listener.on_end(record(repository, clock, written));
}

/// Everything the model must read to write `turn`: the system prompt, if
/// any, then every message so far, the reply it goes on with last.
///
/// An earlier reply cut before its answer is left out: it says nothing.
/// Messages the user sent in a row, those before having got no reply (a
/// crash, an engine error, a stop before the first word), become one: the
/// chat templates of many models refuse a conversation where the user and
/// the model do not take turns. The conversation kept is not changed.
fn prompt(conversation: &Conversation, turn: Turn) -> Vec<Message> {
    let mut prompt = Vec::new();
    if let Some(system_prompt) = conversation.system_prompt() {
        prompt.push(system_prompt.clone());
    }
    let last = conversation.messages().len().saturating_sub(1);
    for (index, message) in conversation.messages().iter().enumerate() {
        let continued = turn == Turn::Continuation && index == last;
        if message.text().trim().is_empty() && !continued {
            continue;
        }
        let previous =
            prompt.pop_if(|previous| previous.role() == Role::User && message.role() == Role::User);
        prompt.push(match previous {
            Some(previous) => previous.followed_by(message.text()),
            None => message.clone(),
        });
    }
    prompt
}

/// Appends the written reply to the stored conversation and saves it.
fn record(
    repository: &mut dyn ConversationRepository,
    clock: &dyn Clock,
    written: Written,
) -> Result<(), ApplicationError> {
    let mut conversation = match repository.load(written.conversation) {
        Ok(conversation) => conversation,
        Err(error) => {
            // The reply's own failure comes first.
            written.outcome?;
            return match error {
                // Deleted while its reply was written: nothing is left to
                // add the reply to, and no one waits for it.
                RepositoryError::NotFound => Ok(()),
                other => Err(other.into()),
            };
        }
    };
    if let Some(model) = &written.model {
        conversation.record_model_used(model);
    }
    written.turn.start(&mut conversation)?;
    let now = clock.now();
    let ended = end_reply(&mut conversation, written, now);
    let saved = repository.save(&conversation);
    ended?;
    saved?;
    Ok(())
}

/// Records how the reply ended, at `now`. Whatever happened, the
/// conversation is no longer replying afterwards, so the user can always
/// send again.
fn end_reply(
    conversation: &mut Conversation,
    written: Written,
    now: Timestamp,
) -> Result<(), ApplicationError> {
    let Written { reply, outcome, .. } = written;
    match outcome {
        Err(error) => {
            conversation.interrupt_reply(reply, Interruption::Stopped, now)?;
            Err(error.into())
        }
        Ok(Some(why)) => {
            // Nothing written is what a stop may leave, not a limit.
            let empty = why != Interruption::Stopped && reply.is_blank();
            conversation.interrupt_reply(reply, why, now)?;
            if empty {
                Err(ApplicationError::EmptyReply)
            } else {
                Ok(())
            }
        }
        Ok(None) => complete_reply(conversation, reply, now),
    }
}

/// Appends the finished reply. One without an answer cannot be a complete
/// message: it is reported as empty, and only what the model thought is
/// kept.
fn complete_reply(
    conversation: &mut Conversation,
    reply: Reply,
    now: Timestamp,
) -> Result<(), ApplicationError> {
    match conversation.complete_reply(reply.clone(), now) {
        Ok(()) => Ok(()),
        Err(DomainError::EmptyText) => {
            conversation.interrupt_reply(reply, Interruption::Stopped, now)?;
            Err(ApplicationError::EmptyReply)
        }
        Err(other) => Err(other.into()),
    }
}

#[cfg(test)]
mod tests {
    use std::cell::OnceCell;
    use std::panic::{AssertUnwindSafe, catch_unwind};
    use std::rc::Rc;

    use libria_domain::{MaxTokens, ModelFormat, Temperature};
    use uuid::Uuid;

    use super::*;
    use crate::fakes::{FakeClock, FakeConversationRepository, FakeEngine, FakeReplyListener};
    use crate::ports::ThinkingControls;
    use crate::queue::GenerationState;
    use crate::use_cases::{continue_reply, retry_reply, submit_message};

    fn some_id() -> ConversationId {
        ConversationId::from_uuid(Uuid::from_u128(1))
    }

    fn at(millis: i64) -> Timestamp {
        Timestamp::from_unix_millis(millis)
    }

    fn user(text: &str) -> Message {
        Message::new(Role::User, text).unwrap()
    }

    fn assistant(text: &str) -> Message {
        Message::new(Role::Assistant, text).unwrap()
    }

    fn assert_ends_with_interrupted_reply(conversation: &Conversation, text: &str) {
        let reply = conversation.messages().last().expect("a last message");
        assert_eq!(reply.role(), Role::Assistant);
        assert_eq!(reply.text(), text);
        assert_eq!(reply.interruption(), Some(Interruption::Stopped));
    }

    /// The ports a reply goes through, with one stored conversation.
    struct Setup {
        queue: GenerationQueue<FakeReplyListener>,
        engine: FakeEngine,
        repository: FakeConversationRepository,
        clock: FakeClock,
    }

    impl Setup {
        /// An empty conversation stored at 1 s, and `engine`.
        fn new(engine: FakeEngine) -> Self {
            Self::holding(Conversation::new(some_id(), at(1_000)), engine)
        }

        /// `conversation` stored as it is, and `engine`.
        fn holding(conversation: Conversation, engine: FakeEngine) -> Self {
            let mut repository = FakeConversationRepository::default();
            repository.save(&conversation).unwrap();
            Self {
                queue: GenerationQueue::new(),
                engine,
                repository,
                clock: FakeClock::at(at(1_000)),
            }
        }

        /// Submits `text`, and returns what its listener hears.
        fn submit(&mut self, text: &str) -> FakeReplyListener {
            let listener = FakeReplyListener::default();
            submit_message(
                &mut self.queue,
                &mut self.repository,
                &self.clock,
                some_id(),
                text,
                listener.clone(),
            );
            listener
        }

        fn start(&mut self) -> ReplyJob<FakeReplyListener> {
            self.start_with(ReplyChoices::default())
        }

        fn start_with(&mut self, choices: ReplyChoices) -> ReplyJob<FakeReplyListener> {
            start_next_reply(&mut self.queue, &self.repository, choices).expect("a reply to start")
        }

        fn write(&mut self, job: ReplyJob<FakeReplyListener>) -> WrittenReply<FakeReplyListener> {
            write_reply(&mut self.engine, job)
        }

        fn finish(&mut self, reply: WrittenReply<FakeReplyListener>) {
            finish_reply(&mut self.queue, &mut self.repository, &self.clock, reply);
        }

        /// Submits `text` and has the reply written to its end; returns
        /// what its listener heard.
        fn send(&mut self, text: &str) -> FakeReplyListener {
            let listener = self.submit(text);
            let job = self.start();
            let reply = self.write(job);
            self.finish(reply);
            listener
        }

        fn stored(&self) -> Conversation {
            self.repository.load(some_id()).unwrap()
        }
    }

    /// A listener that presses stop once it has heard `after` chunks, as
    /// the user would while the reply is written. The stop button is wired
    /// once the reply has started, since its signal only exists from then.
    struct StoppingListener {
        // `OnceCell` holds a value set once, later than the listener is made;
        // `Rc` shares it with the test, which wires it.
        stop_button: Rc<OnceCell<StopSignal>>,
        after: usize,
        heard: FakeReplyListener,
    }

    impl StoppingListener {
        /// The listener, the stop button the test wires, and what the
        /// listener hears.
        fn new(after: usize) -> (Self, Rc<OnceCell<StopSignal>>, FakeReplyListener) {
            let stop_button = Rc::new(OnceCell::new());
            let heard = FakeReplyListener::default();
            let listener = Self {
                stop_button: Rc::clone(&stop_button),
                after,
                heard: heard.clone(),
            };
            (listener, stop_button, heard)
        }
    }

    impl ReplyListener for StoppingListener {
        fn on_chunk(&mut self, part: ReplyPart, chunk: &str) {
            self.heard.on_chunk(part, chunk);
            if self.heard.chunks().len() == self.after {
                self.stop_button.get().expect("a wired stop button").raise();
            }
        }

        fn on_context(&mut self, context: ContextUse) {
            self.heard.on_context(context);
        }

        fn on_end(self, outcome: Result<(), ApplicationError>) {
            self.heard.on_end(outcome);
        }
    }

    #[test]
    fn the_listener_hears_each_chunk_in_order_then_that_the_reply_ended() {
        let mut setup = Setup::new(FakeEngine::replying(&["Hi", " there", "!"]));

        let listener = setup.send("Hello");

        assert_eq!(listener.chunks(), ["Hi", " there", "!"]);
        assert_eq!(listener.end(), Some(Ok(())));
    }

    #[test]
    fn the_full_reply_is_stored_after_the_message() {
        let mut setup = Setup::new(FakeEngine::replying(&["Hi", " there", "!"]));

        setup.send("Hello");

        let stored = setup.stored();
        assert_eq!(stored.messages(), [user("Hello"), assistant("Hi there!")]);
        assert!(!stored.is_replying());
    }

    #[test]
    fn once_the_reply_is_stored_the_conversation_is_idle_again() {
        let mut setup = Setup::new(FakeEngine::replying(&["Hi"]));
        setup.submit("Hello");
        let job = setup.start();
        let reply = setup.write(job);
        let while_written = setup.queue.state(some_id());

        setup.finish(reply);

        assert_eq!(while_written, GenerationState::Generating);
        assert_eq!(setup.queue.state(some_id()), GenerationState::Idle);
    }

    #[test]
    fn messages_left_without_a_reply_reach_the_engine_as_one_with_the_next() {
        // Many models' own templates refuse two messages in a row from the
        // user, and a conversation has some after a crash.
        let crash = InferenceError::EngineCrashed("signal: 11".to_owned());
        let mut setup = Setup::new(FakeEngine::default().then_failing(crash));
        setup.send("Hello");
        setup.send("Are you there?");

        setup.engine = FakeEngine::replying(&["Hi"]);
        setup.send("Please answer.");
        setup.send("Thanks");

        let calls = setup.engine.generate_calls();
        let joined = user("Hello\n\nAre you there?\n\nPlease answer.");
        assert_eq!(calls[0].messages, std::slice::from_ref(&joined));
        assert_eq!(calls[1].messages, [joined, assistant("Hi"), user("Thanks")]);
        // What the user wrote is kept as they wrote it.
        assert_eq!(
            setup.stored().messages()[..3],
            [
                user("Hello"),
                user("Are you there?"),
                user("Please answer.")
            ]
        );
    }

    #[test]
    fn the_engine_gets_the_system_prompt_the_whole_history_and_the_params() {
        let conversation =
            Conversation::with_system_prompt(some_id(), "Be brief.", at(1_000)).unwrap();
        let mut setup = Setup::holding(conversation, FakeEngine::replying(&["Hi"]));
        let choices = ReplyChoices {
            temperature: Some(Temperature::new(0.2).unwrap()),
            ..Default::default()
        };
        setup.send("Hello");

        setup.submit("Again");
        let job = setup.start_with(choices);
        setup.write(job);

        let second_call = &setup.engine.generate_calls()[1];
        assert_eq!(
            second_call.messages,
            [
                Message::new(Role::System, "Be brief.").unwrap(),
                user("Hello"),
                assistant("Hi"),
                user("Again"),
            ]
        );
        assert_eq!(
            second_call.params,
            GenerationParams {
                temperature: choices.temperature,
                ..Default::default()
            }
        );
    }

    #[test]
    fn the_conversation_is_updated_when_the_reply_ends() {
        let mut setup = Setup::new(FakeEngine::replying(&["Hi", "!"]));
        setup.submit("Hello");
        let job = setup.start();
        let reply = setup.write(job);

        // The reply took time: the clock has moved on.
        setup.clock.set(at(5_000));
        setup.finish(reply);

        assert_eq!(setup.stored().updated_at(), at(5_000));
    }

    #[test]
    fn the_model_that_replied_is_remembered() {
        let mut engine = FakeEngine::replying(&["Hi"]);
        let model = ModelDescriptor::new("Tiny", "/models/tiny.gguf", ModelFormat::Gguf).unwrap();
        engine.load_model(&model).unwrap();
        let mut setup = Setup::new(engine);

        setup.send("Hello");

        assert_eq!(setup.stored().last_model_name(), Some("Tiny"));
    }

    #[test]
    fn a_reply_stopped_while_written_ends_after_the_chunk_being_handed_over() {
        let mut engine = FakeEngine::replying(&["Once", " upon", " a time"]);
        let (listener, stop_button, heard) = StoppingListener::new(2);
        let stop = StopSignal::default();
        stop_button.set(stop.clone()).unwrap();
        let job = ReplyJob {
            conversation: some_id(),
            turn: Turn::Reply,
            prompt: vec![user("Tell me a story")],
            choices: ReplyChoices::default(),
            thinking: ThinkingChoice::default(),
            stop,
            end_reasoning: StopSignal::default(),
            listener,
        };

        let reply = write_reply(&mut engine, job);

        assert_eq!(heard.chunks(), ["Once", " upon"]);
        assert_eq!(reply.written.reply, "Once upon".into());
        assert_eq!(reply.written.outcome, Ok(Some(Interruption::Stopped)));
    }

    #[test]
    fn a_stopped_reply_keeps_the_text_heard_marked_interrupted() {
        let mut repository = FakeConversationRepository::default();
        repository
            .save(&Conversation::new(some_id(), at(1_000)))
            .unwrap();
        let mut queue = GenerationQueue::new();
        let mut engine = FakeEngine::replying(&["Once", " upon", " a time"]);
        let clock = FakeClock::default();
        let (listener, stop_button, heard) = StoppingListener::new(2);
        let id = some_id();
        submit_message(
            &mut queue,
            &mut repository,
            &clock,
            id,
            "Tell me a story",
            listener,
        );

        let job = start_next_reply(&mut queue, &repository, ReplyChoices::default()).unwrap();
        stop_button.set(job.stop.clone()).unwrap();
        let reply = write_reply(&mut engine, job);
        finish_reply(&mut queue, &mut repository, &clock, reply);

        assert_eq!(heard.end(), Some(Ok(())));
        let stored = repository.load(id).unwrap();
        assert_eq!(stored.messages().len(), 2);
        assert_ends_with_interrupted_reply(&stored, "Once upon");
        assert!(!stored.is_replying());
    }

    #[test]
    fn a_reply_stopped_before_the_engine_starts_never_reaches_it() {
        let mut setup = Setup::new(FakeEngine::replying(&["Hi"]));
        let listener = setup.submit("Hello");
        let job = setup.start();

        setup.queue.cancel(some_id());
        let reply = setup.write(job);
        setup.finish(reply);

        assert!(setup.engine.generate_calls().is_empty());
        assert!(listener.chunks().is_empty());
        assert_eq!(listener.end(), Some(Ok(())));
        assert_eq!(setup.stored().messages(), [user("Hello")]);
    }

    #[test]
    fn an_engine_error_keeps_the_partial_text_marked_interrupted() {
        let failure = InferenceError::EngineFailure("out of memory".to_owned());
        let mut setup = Setup::new(FakeEngine::replying(&["Once"]).then_failing(failure.clone()));

        let listener = setup.send("Tell me a story");

        assert_eq!(
            listener.end(),
            Some(Err(ApplicationError::Inference(failure)))
        );
        let stored = setup.stored();
        assert_eq!(stored.messages().len(), 2);
        assert_ends_with_interrupted_reply(&stored, "Once");
        assert!(!stored.is_replying());
    }

    #[test]
    fn an_engine_error_before_any_text_keeps_only_the_user_message() {
        let mut setup =
            Setup::new(FakeEngine::default().then_failing(InferenceError::ContextTooLong));

        let listener = setup.send("Hello");

        assert_eq!(
            listener.end(),
            Some(Err(ApplicationError::Inference(
                InferenceError::ContextTooLong
            )))
        );
        let stored = setup.stored();
        assert_eq!(stored.messages(), [user("Hello")]);
        assert!(!stored.is_replying());
    }

    #[test]
    fn a_conversation_interrupted_by_an_error_takes_the_next_message() {
        let failure = InferenceError::EngineFailure("out of memory".to_owned());
        let mut setup = Setup::new(FakeEngine::replying(&["Once"]).then_failing(failure));
        setup.send("Tell me a story");

        setup.engine = FakeEngine::replying(&["Sorry."]);
        let listener = setup.send("Go on");

        assert_eq!(listener.end(), Some(Ok(())));
        let stored = setup.stored();
        assert_eq!(stored.messages().len(), 4);
        assert_eq!(
            stored.messages()[1].interruption(),
            Some(Interruption::Stopped)
        );
        assert_eq!(stored.messages()[3], assistant("Sorry."));
    }

    #[test]
    fn a_crash_while_the_reply_is_written_loses_only_the_reply() {
        let mut setup = Setup::new(FakeEngine::replying(&["Once", " upon"]));
        setup.submit("Tell me a story");
        let job = setup.start();
        let crashing = ReplyJob {
            conversation: job.conversation,
            turn: job.turn,
            prompt: job.prompt,
            choices: job.choices,
            thinking: job.thinking,
            stop: job.stop,
            end_reasoning: job.end_reasoning,
            listener: Crashing,
        };

        // A panic in the middle of the reply stands for the app dying there.
        let crash = catch_unwind(AssertUnwindSafe(|| {
            write_reply(&mut setup.engine, crashing)
        }));

        assert!(crash.is_err());
        let stored = setup.stored();
        assert_eq!(stored.messages(), [user("Tell me a story")]);
        assert!(!stored.is_replying());
        // The app starts again with an empty queue.
        setup.queue = GenerationQueue::new();
        assert_eq!(setup.send("Tell me a story").end(), Some(Ok(())));
    }

    /// A listener that makes the app crash as soon as the reply starts.
    struct Crashing;

    impl ReplyListener for Crashing {
        fn on_chunk(&mut self, _part: ReplyPart, _chunk: &str) {
            panic!("the app stops here")
        }

        fn on_context(&mut self, _context: ContextUse) {}

        fn on_end(self, _outcome: Result<(), ApplicationError>) {}
    }

    #[test]
    fn when_the_reply_cannot_be_stored_the_failure_is_reported() {
        let mut setup = Setup::new(FakeEngine::replying(&["Hi"]));
        let failure = RepositoryError::StorageFailure("disk full".to_owned());
        setup.repository.fail_saves_after(1, failure.clone());

        let listener = setup.send("Hello");

        assert_eq!(
            listener.end(),
            Some(Err(ApplicationError::Repository(failure)))
        );
        assert_eq!(setup.stored().messages(), [user("Hello")]);
        assert_eq!(setup.queue.state(some_id()), GenerationState::Idle);
    }

    #[test]
    fn when_the_reply_fails_and_cannot_be_stored_the_reply_failure_is_reported() {
        let mut setup =
            Setup::new(FakeEngine::default().then_failing(InferenceError::ContextTooLong));
        let failure = RepositoryError::StorageFailure("disk full".to_owned());
        setup.repository.fail_saves_after(1, failure);

        let listener = setup.send("Hello");

        assert_eq!(
            listener.end(),
            Some(Err(ApplicationError::Inference(
                InferenceError::ContextTooLong
            )))
        );
    }

    #[test]
    fn a_reply_without_text_ends_the_reply_and_is_reported() {
        let mut setup = Setup::new(FakeEngine::replying(&[" ", "\n"]));

        let listener = setup.send("Hello");

        assert_eq!(listener.end(), Some(Err(ApplicationError::EmptyReply)));
        let stored = setup.stored();
        assert_eq!(stored.messages(), [user("Hello")]);
        assert!(!stored.is_replying());
    }

    #[test]
    fn a_conversation_that_cannot_be_read_when_its_turn_comes_is_reported_and_skipped() {
        let mut setup = Setup::new(FakeEngine::replying(&["Hi"]));
        let other = ConversationId::from_uuid(Uuid::from_u128(2));
        setup
            .repository
            .save(&Conversation::new(other, at(1_000)))
            .unwrap();
        let lost = setup.submit("Hello");
        let next = FakeReplyListener::default();
        submit_message(
            &mut setup.queue,
            &mut setup.repository,
            &setup.clock,
            other,
            "Hi",
            next.clone(),
        );
        // Removed behind the use cases' back, as a damaged file would lose it.
        setup.repository.delete(some_id()).unwrap();

        let job = setup.start();

        assert_eq!(
            lost.end(),
            Some(Err(ApplicationError::Repository(RepositoryError::NotFound)))
        );
        assert_eq!(setup.queue.state(some_id()), GenerationState::Idle);
        assert_eq!(job.conversation, other);
    }

    /// An engine whose model thinks before it answers "Paris.", and can be
    /// asked to answer at once.
    fn thinker() -> FakeEngine {
        let controls = ThinkingControls {
            can_be_turned_off: true,
            can_be_ended: true,
            efforts: Vec::new(),
        };
        FakeEngine::replying(&["Paris", "."]).thinking(&["The capital", " of France."], controls)
    }

    fn thought(reasoning: &str, answer: &str) -> Reply {
        Reply {
            reasoning: reasoning.to_owned(),
            answer: answer.to_owned(),
        }
    }

    #[test]
    fn the_listener_hears_which_part_each_chunk_belongs_to_and_both_are_stored() {
        let mut setup = Setup::new(thinker());

        let listener = setup.send("Capital of France?");

        assert_eq!(listener.reasoning(), ["The capital", " of France."]);
        assert_eq!(listener.chunks(), ["Paris", "."]);
        assert_eq!(
            setup.stored().messages()[1],
            Message::reply(thought("The capital of France.", "Paris."), None).unwrap()
        );
    }

    #[test]
    fn a_conversation_told_not_to_think_tells_the_engine() {
        let mut conversation = Conversation::new(some_id(), at(1_000));
        let at_once = ThinkingChoice {
            enabled: false,
            ..ThinkingChoice::default()
        };
        conversation.set_thinking(at_once);
        let mut setup = Setup::holding(conversation, thinker());

        let listener = setup.send("Capital of France?");

        assert_eq!(setup.engine.generate_calls()[0].params.thinking, at_once);
        assert!(listener.reasoning().is_empty());
        assert_eq!(setup.stored().messages()[1], assistant("Paris."));
    }

    #[test]
    fn asked_to_end_its_reasoning_the_model_answers_with_what_it_thought() {
        let mut setup = Setup::new(thinker());
        let listener = setup.submit("Capital of France?");
        let job = setup.start();

        // Before the first word: the request holds until the model thinks.
        setup.queue.end_reasoning(some_id());
        let reply = setup.write(job);
        setup.finish(reply);

        assert_eq!(listener.reasoning(), ["The capital"]);
        assert_eq!(
            setup.stored().messages()[1],
            Message::reply(thought("The capital", "Paris."), None).unwrap()
        );
    }

    #[test]
    fn the_engine_gets_the_reasoning_of_earlier_replies_apart_from_their_text() {
        let mut setup = Setup::new(thinker());
        setup.send("Capital of France?");

        setup.send("Of Spain?");

        // The engine knows whether its model reads it again.
        assert_eq!(
            setup.engine.generate_calls()[1].messages[1],
            Message::reply(thought("The capital of France.", "Paris."), None).unwrap()
        );
    }

    /// Settings that cut a reply after `max_tokens` chunks of the fake
    /// engine.
    fn at_most(max_tokens: u32) -> ReplyChoices {
        ReplyChoices {
            max_tokens: Some(MaxTokens::new(max_tokens).unwrap()),
            ..Default::default()
        }
    }

    impl Setup {
        /// Submits `text` and has a reply of at most `max_tokens` written.
        fn send_with(&mut self, text: &str, choices: ReplyChoices) -> FakeReplyListener {
            let listener = self.submit(text);
            let job = self.start_with(choices);
            let reply = self.write(job);
            self.finish(reply);
            listener
        }

        /// Asks the model to go on with its last reply, and has it written.
        fn go_on(&mut self, choices: ReplyChoices) -> FakeReplyListener {
            let listener = FakeReplyListener::default();
            continue_reply(
                &mut self.queue,
                &self.repository,
                some_id(),
                listener.clone(),
            );
            let job = self.start_with(choices);
            let reply = self.write(job);
            self.finish(reply);
            listener
        }

        /// Asks the model again for the answer it did not give, and has it
        /// written.
        fn retry(&mut self) -> FakeReplyListener {
            let listener = FakeReplyListener::default();
            retry_reply(
                &mut self.queue,
                &self.repository,
                some_id(),
                listener.clone(),
            );
            let job = self.start_with(ReplyChoices::default());
            let reply = self.write(job);
            self.finish(reply);
            listener
        }
    }

    #[test]
    fn a_reply_cut_at_max_tokens_is_recorded_as_such_not_as_finished() {
        let mut setup = Setup::new(FakeEngine::replying(&["Once", " upon", " a time"]));

        let listener = setup.send_with("Tell me a story", at_most(2));

        // Not a failure: the text is kept, and says why it stops there.
        assert_eq!(listener.end(), Some(Ok(())));
        assert_eq!(
            setup.stored().messages()[1],
            Message::reply("Once upon".into(), Some(Interruption::MaxTokens(2))).unwrap()
        );
    }

    #[test]
    fn a_reply_cut_by_a_full_context_window_is_recorded_as_such() {
        let engine = FakeEngine::replying(&["Once", " upon", " a time"]).with_context_window(6);
        let mut setup = Setup::new(engine);

        let listener = setup.send_with("Tell me a story", at_most(10));

        assert_eq!(listener.end(), Some(Ok(())));
        assert_eq!(
            setup.stored().messages()[1],
            Message::reply("Once upon".into(), Some(Interruption::FullContext(6))).unwrap()
        );
    }

    #[test]
    fn a_reply_that_goes_on_is_given_to_the_engine_last_and_becomes_one_message() {
        let mut setup = Setup::new(FakeEngine::replying(&["Once", " upon"]));
        setup.send_with("Tell me a story", at_most(1));

        setup.engine = FakeEngine::replying(&[" upon", " a time."]);
        let listener = setup.go_on(ReplyChoices::default());

        assert_eq!(listener.chunks(), [" upon", " a time."]);
        assert_eq!(listener.end(), Some(Ok(())));
        let cut = Message::reply("Once".into(), Some(Interruption::MaxTokens(1))).unwrap();
        assert_eq!(
            setup.engine.generate_calls()[0].messages,
            [user("Tell me a story"), cut]
        );
        assert_eq!(
            setup.stored().messages(),
            [user("Tell me a story"), assistant("Once upon a time.")]
        );
    }

    #[test]
    fn a_reply_cut_while_the_model_thought_goes_on_from_there() {
        let mut setup = Setup::new(thinker());
        setup.send_with("Capital of France?", at_most(1));

        setup.engine = FakeEngine::replying(&["Paris."]);
        setup.go_on(ReplyChoices::default());

        assert_eq!(
            setup.engine.generate_calls()[0].messages[1].reasoning(),
            Some("The capital")
        );
        assert_eq!(
            setup.stored().messages()[1],
            Message::reply(thought("The capital", "Paris."), None).unwrap()
        );
    }

    #[test]
    fn a_reply_that_could_not_go_on_stays_as_it_was_and_can_be_asked_again() {
        let mut setup = Setup::new(FakeEngine::replying(&["Once", " upon"]));
        setup.send_with("Tell me a story", at_most(1));
        let before = setup.stored().messages().to_vec();
        let crash = InferenceError::EngineCrashed("signal: 11".to_owned());

        setup.engine = FakeEngine::default().then_failing(crash.clone());
        let listener = setup.go_on(ReplyChoices::default());

        assert_eq!(
            listener.end(),
            Some(Err(ApplicationError::Inference(crash)))
        );
        assert_eq!(setup.stored().messages(), before);
    }

    #[test]
    fn a_reply_cut_before_its_answer_is_not_read_again_with_the_next_message() {
        // It would be an empty message, which chat templates lay out anyhow,
        // and leave two of the user's in a row when taken out.
        let mut setup = Setup::new(thinker());
        setup.send_with("Capital of France?", at_most(1));

        setup.send("Quickly, please.");

        assert_eq!(
            setup.engine.generate_calls()[1].messages,
            [user("Capital of France?\n\nQuickly, please.")]
        );
        assert_eq!(setup.stored().messages().len(), 4);
    }

    #[test]
    fn a_model_that_thinks_and_never_answers_is_reported_and_its_reasoning_kept() {
        let engine = FakeEngine::default().thinking(&["Hmm"], ThinkingControls::default());
        let mut setup = Setup::new(engine);

        let listener = setup.send("Hello");

        assert_eq!(listener.end(), Some(Err(ApplicationError::EmptyReply)));
        assert_eq!(
            setup.stored().messages()[1],
            Message::reply(thought("Hmm", ""), Some(Interruption::Stopped)).unwrap()
        );
    }

    #[test]
    fn an_empty_reply_tried_again_reads_the_message_once_and_answers_it() {
        let mut setup = Setup::new(FakeEngine::default());
        let empty = setup.send("Hello");

        setup.engine = FakeEngine::replying(&["Hi", "!"]);
        let listener = setup.retry();

        assert_eq!(empty.end(), Some(Err(ApplicationError::EmptyReply)));
        assert_eq!(listener.chunks(), ["Hi", "!"]);
        assert_eq!(listener.end(), Some(Ok(())));
        assert_eq!(setup.engine.generate_calls()[0].messages, [user("Hello")]);
        assert_eq!(setup.stored().messages(), [user("Hello"), assistant("Hi!")]);
    }

    #[test]
    fn a_reasoning_without_an_answer_is_neither_read_nor_kept_once_tried_again() {
        let engine = FakeEngine::default().thinking(&["Hmm"], ThinkingControls::default());
        let mut setup = Setup::new(engine);
        setup.send("Hello");

        setup.engine = FakeEngine::replying(&["Hi!"]);
        setup.retry();

        assert_eq!(setup.engine.generate_calls()[0].messages, [user("Hello")]);
        assert_eq!(setup.stored().messages(), [user("Hello"), assistant("Hi!")]);
    }

    #[test]
    fn a_reply_cut_by_a_limit_before_any_word_is_reported_as_empty() {
        let mut setup = Setup::new(FakeEngine::replying(&[" ", "Hi"]));

        let listener = setup.send_with("Hello", at_most(1));

        assert_eq!(listener.end(), Some(Err(ApplicationError::EmptyReply)));
        assert_eq!(setup.stored().messages(), [user("Hello")]);
    }

    #[test]
    fn a_reply_is_as_long_as_suits_the_window_unless_the_user_chose_its_length() {
        let engine = || FakeEngine::replying(&["Hi"]).with_context_window(16_384);
        let longest = |choices| {
            let mut setup = Setup::new(engine());
            setup.send_with("Hello", choices);
            setup.engine.generate_calls()[0].params.max_tokens.value()
        };

        assert_eq!(longest(ReplyChoices::default()), 4_096);
        assert_eq!(longest(at_most(300)), 300);
    }

    #[test]
    fn a_model_that_reasons_gets_more_room_for_its_reply() {
        let mut setup = Setup::new(thinker().with_context_window(16_384));

        setup.send("Capital of France?");

        let params = setup.engine.generate_calls()[0].params;
        assert_eq!(params.max_tokens.value(), 8_192);
    }

    /// The tokens and the state of each use of the window heard.
    fn contexts(listener: &FakeReplyListener) -> Vec<(u32, bool)> {
        let told = listener.contexts();
        told.iter()
            .map(|context| (context.tokens, context.is_nearly_full()))
            .collect()
    }

    #[test]
    fn the_use_of_the_window_is_told_before_the_reply_and_once_it_is_written() {
        let engine = FakeEngine::replying(&["Once ", "upon ", "a ", "time."]);
        let mut setup = Setup::new(engine.with_context_window(20));

        let listener = setup.send_with("Tell me a story", at_most(10));

        // 4 words, then 4 more and the next message, counted as one.
        assert_eq!(contexts(&listener), [(4, false), (9, false)]);
        assert_eq!(listener.contexts()[0].window, 20);
        assert_eq!(listener.contexts()[0].longest_reply.value(), 10);
    }

    #[test]
    fn the_user_is_warned_while_a_next_message_still_fits() {
        let engine = FakeEngine::replying(&["Once ", "upon ", "a ", "time."]);
        let mut setup = Setup::new(engine.with_context_window(18));

        let first = setup.send_with("Tell me a story", at_most(10));
        let second = setup.send_with("Go on", at_most(4));

        assert_eq!(contexts(&first), [(4, false), (9, true)]);
        assert_eq!(second.end(), Some(Ok(())));
    }

    #[test]
    fn a_reply_that_goes_on_counts_whole_in_the_window() {
        let mut setup =
            Setup::new(FakeEngine::replying(&["Once ", "upon "]).with_context_window(50));
        setup.send_with("Tell me a story", at_most(1));

        setup.engine = FakeEngine::replying(&["upon ", "a time."]).with_context_window(50);
        let listener = setup.go_on(at_most(10));

        assert_eq!(contexts(&listener), [(5, false), (9, false)]);
    }

    #[test]
    fn a_conversation_too_long_to_be_answered_is_told_before_it_is_refused() {
        let mut setup = Setup::new(FakeEngine::replying(&["Hi"]).with_context_window(3));

        let listener = setup.send_with("Tell me a story", at_most(1));

        assert_eq!(contexts(&listener), [(4, true)]);
        assert_eq!(
            listener.end(),
            Some(Err(ApplicationError::Inference(
                InferenceError::ContextTooLong
            )))
        );
    }

    #[test]
    fn an_engine_that_cannot_count_still_replies() {
        let failure = InferenceError::EngineFailure("no such endpoint".to_owned());
        let engine = FakeEngine::replying(&["Hi"]).with_context_window(50);
        let mut setup = Setup::new(engine.failing_to_count(failure));

        let listener = setup.send("Hello");

        assert!(listener.contexts().is_empty());
        assert_eq!(listener.end(), Some(Ok(())));
        assert_eq!(setup.stored().messages()[1], assistant("Hi"));
    }

    #[test]
    fn a_reply_stopped_before_it_starts_counts_nothing() {
        let mut setup = Setup::new(FakeEngine::replying(&["Hi"]).with_context_window(50));
        let listener = setup.submit("Hello");
        let job = setup.start();

        setup.queue.cancel(some_id());
        let reply = setup.write(job);
        setup.finish(reply);

        assert!(listener.contexts().is_empty());
    }
}
