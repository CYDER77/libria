//! How several conversations share one loaded model: the replies they ask
//! for wait their turn in a queue, and the model writes one at a time.
//!
//! [`GenerationQueue`] only keeps the books (who waits, who is being
//! answered, whether a model is loading). It does no I/O and starts no
//! thread, so its rules are tested on their own. The use cases
//! `submit_message`, `start_next_reply`, `write_reply` and `finish_reply`
//! move a request through it.

use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use libria_domain::{Conversation, ConversationId, DomainError};

use crate::ApplicationError;
use crate::ports::ReplyListener;

/// Where a conversation stands with the model, for the screen to show.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GenerationState {
    /// No reply is asked for: the user can write.
    Idle,
    /// A reply is asked for and waits behind other conversations.
    Queued,
    /// The model is writing the reply.
    Generating,
}

/// A conversation that moved to a new [`GenerationState`].
///
/// The fields are public because it is plain data.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StateChange {
    /// The conversation that moved.
    pub conversation: ConversationId,
    /// Where it stands now.
    pub state: GenerationState,
}

/// What a request asks the model to write.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Turn {
    /// A reply to the user's last message.
    Reply,
    /// The rest of its last reply, which its length had cut.
    Continuation,
    /// Another try at a reply that brought no answer.
    Retry,
}

impl Turn {
    /// Starts this turn in `conversation`, whose rules may refuse it.
    pub(crate) fn start(self, conversation: &mut Conversation) -> Result<(), DomainError> {
        match self {
            Self::Reply => conversation.start_reply(),
            Self::Continuation => conversation.continue_reply(),
            Self::Retry => conversation.retry_reply(),
        }
    }
}

/// Asks a reply being written to stop, or its reasoning alone to end.
/// Clones share one signal, so the queue can raise it on one thread while
/// the engine checks it on another.
#[derive(Debug, Clone, Default)]
pub struct StopSignal(
    // An `Arc` is a pointer shared by several owners, possibly on several
    // threads; an `AtomicBool` is a flag that threads can read and set at
    // the same time without a lock.
    Arc<AtomicBool>,
);

impl StopSignal {
    /// Asks for the stop, which comes after the piece being handed over.
    pub fn raise(&self) {
        self.0.store(true, Ordering::SeqCst);
    }

    /// Whether a stop was asked for.
    pub fn is_raised(&self) -> bool {
        self.0.load(Ordering::SeqCst)
    }
}

/// The replies asked for and not finished yet, first asked first written,
/// one at a time. `L` is the [`ReplyListener`] each request carries; the
/// queue gives it back when the request's turn comes.
///
/// Every change of a conversation's state is also written down, for the
/// caller to collect with [`GenerationQueue::take_state_changes`].
#[derive(Debug)]
pub struct GenerationQueue<L> {
    waiting: VecDeque<Waiting<L>>,
    running: Option<Running>,
    loading_model: bool,
    changes: Vec<StateChange>,
}

/// A request that waits for its turn.
#[derive(Debug)]
struct Waiting<L> {
    conversation: ConversationId,
    turn: Turn,
    listener: L,
}

/// The request whose reply is being written.
#[derive(Debug)]
struct Running {
    conversation: ConversationId,
    stop: StopSignal,
    end_reasoning: StopSignal,
}

/// A request whose turn has come, taken off the queue.
#[derive(Debug)]
pub(crate) struct Started<L> {
    pub(crate) conversation: ConversationId,
    pub(crate) turn: Turn,
    pub(crate) listener: L,
    pub(crate) stop: StopSignal,
    pub(crate) end_reasoning: StopSignal,
}

// Written by hand: `#[derive(Default)]` would ask `L` to have a default
// too, which a listener has no reason to have.
impl<L> Default for GenerationQueue<L> {
    fn default() -> Self {
        Self {
            waiting: VecDeque::new(),
            running: None,
            loading_model: false,
            changes: Vec::new(),
        }
    }
}

impl<L: ReplyListener> GenerationQueue<L> {
    /// An empty queue, with no model loading.
    pub fn new() -> Self {
        Self::default()
    }

    /// Where `conversation` stands.
    pub fn state(&self, conversation: ConversationId) -> GenerationState {
        if self.is_running(conversation) {
            GenerationState::Generating
        } else if self.position(conversation).is_some() {
            GenerationState::Queued
        } else {
            GenerationState::Idle
        }
    }

    /// The state changes since the last call, oldest first.
    pub fn take_state_changes(&mut self) -> Vec<StateChange> {
        std::mem::take(&mut self.changes)
    }

    /// Notes that a model starts loading. Refused with
    /// [`ApplicationError::ModelInUse`] while a reply is queued or being
    /// written, and with [`ApplicationError::ModelLoading`] while another
    /// model loads. No reply starts until [`Self::end_model_load`].
    pub fn begin_model_load(&mut self) -> Result<(), ApplicationError> {
        if self.loading_model {
            return Err(ApplicationError::ModelLoading);
        }
        if self.running.is_some() || !self.waiting.is_empty() {
            return Err(ApplicationError::ModelInUse);
        }
        self.loading_model = true;
        Ok(())
    }

    /// Notes that the model has loaded, or failed to: replies can start
    /// again.
    pub fn end_model_load(&mut self) {
        self.loading_model = false;
    }

    /// Withdraws the reply asked for in `conversation` when it still waits:
    /// its listener hears at once that it ended (`Ok`), and the other
    /// requests keep their order. When the reply is being written, asks it
    /// to stop instead; it ends as usual, with the text written so far.
    /// Does nothing when the conversation is idle.
    pub fn cancel(&mut self, conversation: ConversationId) {
        if let Some(running) = &self.running
            && running.conversation == conversation
        {
            running.stop.raise();
            return;
        }
        let withdrawn = self
            .position(conversation)
            .and_then(|index| self.waiting.remove(index));
        if let Some(withdrawn) = withdrawn {
            self.record(conversation, GenerationState::Idle);
            withdrawn.listener.on_end(Ok(()));
        }
    }

    /// Asks the reply being written in `conversation` to end its reasoning
    /// and answer. Raised before the model has begun to think, the request
    /// holds until it does. Does nothing when no reply is being written
    /// there.
    pub fn end_reasoning(&self, conversation: ConversationId) {
        if let Some(running) = &self.running
            && running.conversation == conversation
        {
            running.end_reasoning.raise();
        }
    }

    /// Cancels every request, as when the app closes: each waiting reply is
    /// withdrawn (its listener hears at once that it ended), and the reply
    /// being written is asked to stop; it ends as usual, with the text
    /// written so far.
    pub fn cancel_all(&mut self) {
        if let Some(running) = &self.running {
            running.stop.raise();
        }
        for withdrawn in std::mem::take(&mut self.waiting) {
            self.record(withdrawn.conversation, GenerationState::Idle);
            withdrawn.listener.on_end(Ok(()));
        }
    }

    /// Whether a reply is being written: from its start until it finishes,
    /// stopped or not.
    pub fn is_writing(&self) -> bool {
        self.running.is_some()
    }

    /// Puts a request at the end of the queue. The caller has checked that
    /// `conversation` is idle.
    pub(crate) fn push(&mut self, conversation: ConversationId, turn: Turn, listener: L) {
        self.waiting.push_back(Waiting {
            conversation,
            turn,
            listener,
        });
        self.record(conversation, GenerationState::Queued);
    }

    /// Takes the request at the head of the queue, unless a reply is being
    /// written or a model is loading.
    pub(crate) fn start_next(&mut self) -> Option<Started<L>> {
        if self.running.is_some() || self.loading_model {
            return None;
        }
        let Waiting {
            conversation,
            turn,
            listener,
        } = self.waiting.pop_front()?;
        let stop = StopSignal::default();
        let end_reasoning = StopSignal::default();
        self.running = Some(Running {
            conversation,
            stop: stop.clone(),
            end_reasoning: end_reasoning.clone(),
        });
        self.record(conversation, GenerationState::Generating);
        Some(Started {
            conversation,
            turn,
            listener,
            stop,
            end_reasoning,
        })
    }

    /// Notes that the reply being written for `conversation` has ended.
    pub(crate) fn finish(&mut self, conversation: ConversationId) {
        if self.is_running(conversation) {
            self.running = None;
            self.record(conversation, GenerationState::Idle);
        }
    }

    fn is_running(&self, conversation: ConversationId) -> bool {
        self.running
            .as_ref()
            .is_some_and(|running| running.conversation == conversation)
    }

    /// Where `conversation`'s request stands in the waiting line, if it
    /// waits.
    fn position(&self, conversation: ConversationId) -> Option<usize> {
        self.waiting
            .iter()
            .position(|waiting| waiting.conversation == conversation)
    }

    fn record(&mut self, conversation: ConversationId, state: GenerationState) {
        self.changes.push(StateChange {
            conversation,
            state,
        });
    }
}

#[cfg(test)]
mod tests {
    use libria_domain::ReplyPart;
    use uuid::Uuid;

    use super::*;
    use crate::fakes::FakeReplyListener;

    use GenerationState::{Generating, Idle, Queued};

    fn id(number: u128) -> ConversationId {
        ConversationId::from_uuid(Uuid::from_u128(number))
    }

    fn change(conversation: ConversationId, state: GenerationState) -> StateChange {
        StateChange {
            conversation,
            state,
        }
    }

    /// A queue holding a request for each conversation, in that order,
    /// and the listeners the requests carry.
    fn queue_with(
        conversations: &[ConversationId],
    ) -> (GenerationQueue<FakeReplyListener>, Vec<FakeReplyListener>) {
        let mut queue = GenerationQueue::new();
        let mut listeners = Vec::new();
        for &conversation in conversations {
            let listener = FakeReplyListener::default();
            queue.push(conversation, Turn::Reply, listener.clone());
            listeners.push(listener);
        }
        (queue, listeners)
    }

    /// The conversation of the request that starts next, if one can.
    fn start(queue: &mut GenerationQueue<FakeReplyListener>) -> Option<ConversationId> {
        queue.start_next().map(|started| started.conversation)
    }

    #[test]
    fn a_conversation_that_asked_nothing_is_idle() {
        let queue = GenerationQueue::<FakeReplyListener>::new();

        assert_eq!(queue.state(id(1)), Idle);
    }

    #[test]
    fn a_request_waits_until_it_starts_then_is_generating_until_it_finishes() {
        let (mut queue, _) = queue_with(&[id(1)]);
        let queued = queue.state(id(1));

        start(&mut queue);
        let started = queue.state(id(1));
        queue.finish(id(1));

        assert_eq!(queued, Queued);
        assert_eq!(started, Generating);
        assert_eq!(queue.state(id(1)), Idle);
    }

    #[test]
    fn requests_start_in_the_order_they_were_made() {
        let (mut queue, _) = queue_with(&[id(2), id(1), id(3)]);
        let mut order = Vec::new();

        while let Some(conversation) = start(&mut queue) {
            order.push(conversation);
            queue.finish(conversation);
        }

        assert_eq!(order, [id(2), id(1), id(3)]);
    }

    #[test]
    fn only_one_reply_is_written_at_a_time() {
        let (mut queue, _) = queue_with(&[id(1), id(2)]);

        assert_eq!(start(&mut queue), Some(id(1)));
        assert_eq!(start(&mut queue), None);
        assert_eq!(queue.state(id(2)), Queued);

        queue.finish(id(1));
        assert_eq!(start(&mut queue), Some(id(2)));
    }

    #[test]
    fn a_started_request_hands_back_its_own_listener() {
        let (mut queue, listeners) = queue_with(&[id(1), id(2)]);

        let Started {
            conversation,
            mut listener,
            ..
        } = queue.start_next().unwrap();
        listener.on_chunk(ReplyPart::Answer, "Hi");

        assert_eq!(conversation, id(1));
        assert_eq!(listeners[0].chunks(), ["Hi"]);
        assert!(listeners[1].chunks().is_empty());
    }

    #[test]
    fn nothing_starts_when_nothing_waits() {
        let mut queue = GenerationQueue::<FakeReplyListener>::new();

        assert!(queue.start_next().is_none());
    }

    #[test]
    fn a_waiting_request_can_be_withdrawn_and_its_listener_hears_it_ended() {
        let (mut queue, listeners) = queue_with(&[id(1), id(2), id(3)]);
        start(&mut queue);

        queue.cancel(id(2));

        assert_eq!(queue.state(id(2)), Idle);
        assert_eq!(listeners[1].end(), Some(Ok(())));
        queue.finish(id(1));
        assert_eq!(start(&mut queue), Some(id(3)));
    }

    #[test]
    fn withdrawing_a_request_leaves_the_others_untouched() {
        let (mut queue, listeners) = queue_with(&[id(1), id(2), id(3)]);
        let running = queue.start_next().unwrap();

        queue.cancel(id(2));

        assert!(!running.stop.is_raised());
        assert_eq!(queue.state(id(1)), Generating);
        assert_eq!(queue.state(id(3)), Queued);
        assert_eq!(listeners[0].end(), None);
        assert_eq!(listeners[2].end(), None);
    }

    #[test]
    fn cancelling_the_reply_being_written_asks_it_to_stop() {
        let (mut queue, listeners) = queue_with(&[id(1), id(2)]);
        let running = queue.start_next().unwrap();

        queue.cancel(id(1));

        assert!(running.stop.is_raised());
        // It ends as usual, once the engine has stopped.
        assert_eq!(queue.state(id(1)), Generating);
        assert_eq!(listeners[0].end(), None);
        assert_eq!(queue.state(id(2)), Queued);
    }

    #[test]
    fn each_reply_has_its_own_stop_signal() {
        let (mut queue, _) = queue_with(&[id(1), id(2)]);
        let first = queue.start_next().unwrap();
        queue.cancel(id(1));
        queue.finish(id(1));

        let second = queue.start_next().unwrap();

        assert!(first.stop.is_raised());
        assert!(!second.stop.is_raised());
    }

    #[test]
    fn a_request_says_what_the_model_is_to_write() {
        let mut queue = GenerationQueue::new();
        queue.push(id(1), Turn::Continuation, FakeReplyListener::default());

        assert_eq!(queue.start_next().unwrap().turn, Turn::Continuation);
    }

    #[test]
    fn only_the_reply_being_written_can_be_asked_to_end_its_reasoning() {
        let (mut queue, _) = queue_with(&[id(1), id(2)]);
        let first = queue.start_next().unwrap();

        queue.end_reasoning(id(2));
        let asked_of_a_waiting_one = first.end_reasoning.is_raised();
        queue.end_reasoning(id(1));
        queue.finish(id(1));
        let second = queue.start_next().unwrap();

        assert!(!asked_of_a_waiting_one);
        assert!(first.end_reasoning.is_raised());
        // It goes on, with its answer.
        assert!(!first.stop.is_raised());
        assert!(!second.end_reasoning.is_raised());
    }

    #[test]
    fn cancelling_everything_withdraws_every_waiting_reply_and_stops_the_one_being_written() {
        let (mut queue, listeners) = queue_with(&[id(1), id(2), id(3)]);
        let running = queue.start_next().unwrap();

        queue.cancel_all();

        assert!(running.stop.is_raised());
        assert_eq!(queue.state(id(1)), Generating);
        assert_eq!(listeners[0].end(), None);
        assert_eq!(queue.state(id(2)), Idle);
        assert_eq!(queue.state(id(3)), Idle);
        assert_eq!(listeners[1].end(), Some(Ok(())));
        assert_eq!(listeners[2].end(), Some(Ok(())));
    }

    #[test]
    fn a_reply_is_being_written_from_its_start_until_it_finishes() {
        let (mut queue, _) = queue_with(&[id(1)]);
        let before = queue.is_writing();

        queue.start_next();
        let during = queue.is_writing();
        queue.finish(id(1));

        assert!(!before);
        assert!(during);
        assert!(!queue.is_writing());
    }

    #[test]
    fn cancelling_an_idle_conversation_does_nothing() {
        let (mut queue, listeners) = queue_with(&[id(1)]);

        queue.cancel(id(2));

        assert_eq!(queue.state(id(1)), Queued);
        assert_eq!(listeners[0].end(), None);
    }

    #[test]
    fn a_model_can_load_when_nothing_waits_or_runs() {
        let mut queue = GenerationQueue::<FakeReplyListener>::new();

        assert_eq!(queue.begin_model_load(), Ok(()));
    }

    #[test]
    fn a_model_cannot_load_while_a_reply_waits() {
        let (mut queue, _) = queue_with(&[id(1)]);

        assert_eq!(queue.begin_model_load(), Err(ApplicationError::ModelInUse));
    }

    #[test]
    fn a_model_cannot_load_while_a_reply_is_written() {
        let (mut queue, _) = queue_with(&[id(1)]);
        start(&mut queue);

        assert_eq!(queue.begin_model_load(), Err(ApplicationError::ModelInUse));
    }

    #[test]
    fn a_model_can_load_again_once_every_reply_has_ended() {
        let (mut queue, _) = queue_with(&[id(1), id(2)]);
        queue.cancel(id(2));
        start(&mut queue);
        queue.finish(id(1));

        assert_eq!(queue.begin_model_load(), Ok(()));
    }

    #[test]
    fn a_second_model_cannot_load_while_one_is_loading() {
        let mut queue = GenerationQueue::<FakeReplyListener>::new();
        queue.begin_model_load().unwrap();

        assert_eq!(
            queue.begin_model_load(),
            Err(ApplicationError::ModelLoading)
        );
        queue.end_model_load();
        assert_eq!(queue.begin_model_load(), Ok(()));
    }

    #[test]
    fn a_request_made_while_a_model_loads_waits_for_the_load() {
        let mut queue = GenerationQueue::new();
        queue.begin_model_load().unwrap();
        queue.push(id(1), Turn::Reply, FakeReplyListener::default());

        let during_the_load = start(&mut queue);
        queue.end_model_load();

        assert_eq!(during_the_load, None);
        assert_eq!(queue.state(id(1)), Queued);
        assert_eq!(start(&mut queue), Some(id(1)));
    }

    #[test]
    fn every_state_change_is_written_down_in_order_and_handed_over_once() {
        let (mut queue, _) = queue_with(&[id(1), id(2), id(3)]);
        start(&mut queue);
        queue.cancel(id(3));
        queue.finish(id(1));
        start(&mut queue);

        assert_eq!(
            queue.take_state_changes(),
            [
                change(id(1), Queued),
                change(id(2), Queued),
                change(id(3), Queued),
                change(id(1), Generating),
                change(id(3), Idle),
                change(id(1), Idle),
                change(id(2), Generating),
            ]
        );
        assert_eq!(queue.take_state_changes(), []);
    }

    #[test]
    fn asking_a_running_reply_to_stop_changes_no_state() {
        let (mut queue, _) = queue_with(&[id(1)]);
        start(&mut queue);
        queue.take_state_changes();

        queue.cancel(id(1));

        assert_eq!(queue.take_state_changes(), []);
    }
}
