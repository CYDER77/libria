use libria_domain::ConversationId;

use crate::ApplicationError;
use crate::ports::{ConversationRepository, ReplyListener};
use crate::queue::{GenerationQueue, GenerationState, Turn};

/// Use case: the user asks the model to go on with its last reply, which
/// its length had cut. What it writes now waits its turn in `queue` as a
/// reply does, and is added to that reply once written.
///
/// A refused request changes nothing, and `listener` hears why at once:
/// [`ApplicationError::ReplyPending`] when the conversation already waits
/// for a reply, a domain error when its last message is not a reply cut by
/// its length, a repository error when it is unknown.
pub fn continue_reply<L: ReplyListener>(
    queue: &mut GenerationQueue<L>,
    repository: &dyn ConversationRepository,
    id: ConversationId,
    listener: L,
) {
    queue_turn(queue, repository, id, Turn::Continuation, listener);
}

/// Queues `turn`, one that needs no new message, or tells `listener` why
/// the conversation `id` cannot have it now.
pub(super) fn queue_turn<L: ReplyListener>(
    queue: &mut GenerationQueue<L>,
    repository: &dyn ConversationRepository,
    id: ConversationId,
    turn: Turn,
    listener: L,
) {
    match check_can_start(queue, repository, id, turn) {
        Ok(()) => queue.push(id, turn, listener),
        Err(error) => listener.on_end(Err(error)),
    }
}

fn check_can_start<L: ReplyListener>(
    queue: &GenerationQueue<L>,
    repository: &dyn ConversationRepository,
    id: ConversationId,
    turn: Turn,
) -> Result<(), ApplicationError> {
    if queue.state(id) != GenerationState::Idle {
        return Err(ApplicationError::ReplyPending);
    }
    // The rule is the conversation's; this copy of it is not kept.
    turn.start(&mut repository.load(id)?)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use libria_domain::{Conversation, DomainError, Interruption, Timestamp};
    use uuid::Uuid;

    use super::*;
    use crate::fakes::{FakeConversationRepository, FakeReplyListener};
    use crate::ports::RepositoryError;

    fn some_id() -> ConversationId {
        ConversationId::from_uuid(Uuid::from_u128(1))
    }

    /// A repository with one conversation, its last reply cut by `why`.
    fn repository_with_a_reply_cut_by(why: Interruption) -> FakeConversationRepository {
        let now = Timestamp::from_unix_millis(1_000);
        let mut conversation = Conversation::new(some_id(), now);
        conversation.add_user_message("Hello", now).unwrap();
        conversation.start_reply().unwrap();
        conversation.interrupt_reply("Hi", why, now).unwrap();
        let mut repository = FakeConversationRepository::default();
        repository.save(&conversation).unwrap();
        repository
    }

    fn go_on(
        queue: &mut GenerationQueue<FakeReplyListener>,
        repository: &FakeConversationRepository,
    ) -> FakeReplyListener {
        let listener = FakeReplyListener::default();
        continue_reply(queue, repository, some_id(), listener.clone());
        listener
    }

    #[test]
    fn a_reply_cut_by_its_length_is_queued_to_go_on() {
        let repository = repository_with_a_reply_cut_by(Interruption::MaxTokens(16));
        let mut queue = GenerationQueue::new();

        let listener = go_on(&mut queue, &repository);

        assert_eq!(queue.state(some_id()), GenerationState::Queued);
        assert_eq!(listener.end(), None);
        assert_eq!(queue.start_next().unwrap().turn, Turn::Continuation);
    }

    #[test]
    fn a_reply_that_cannot_go_on_is_refused_and_nothing_is_queued() {
        let repository = repository_with_a_reply_cut_by(Interruption::FullContext(64));
        let mut queue = GenerationQueue::new();

        let listener = go_on(&mut queue, &repository);

        assert_eq!(
            listener.end(),
            Some(Err(DomainError::NoReplyToContinue.into()))
        );
        assert_eq!(queue.state(some_id()), GenerationState::Idle);
    }

    #[test]
    fn a_conversation_that_already_waits_for_a_reply_is_refused() {
        let repository = repository_with_a_reply_cut_by(Interruption::MaxTokens(16));
        let mut queue = GenerationQueue::new();
        go_on(&mut queue, &repository);

        let second = go_on(&mut queue, &repository);

        assert_eq!(second.end(), Some(Err(ApplicationError::ReplyPending)));
    }

    #[test]
    fn an_unknown_conversation_is_not_found() {
        let mut queue = GenerationQueue::new();

        let listener = go_on(&mut queue, &FakeConversationRepository::default());

        assert_eq!(
            listener.end(),
            Some(Err(ApplicationError::Repository(RepositoryError::NotFound)))
        );
    }
}
