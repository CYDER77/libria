use crate::ApplicationError;
use crate::ports::{ConversationRepository, ConversationSummary};

/// Use case: the user looks at their conversations, the most recently
/// updated first.
pub fn list_conversations(
    repository: &dyn ConversationRepository,
) -> Result<Vec<ConversationSummary>, ApplicationError> {
    Ok(repository.list_summaries()?)
}

#[cfg(test)]
mod tests {
    use libria_domain::{ConversationId, ThinkingChoice, Timestamp, Title};

    use super::*;
    use crate::fakes::{FakeClock, FakeConversationRepository, FakeIdGenerator, FakeReplyListener};
    use crate::queue::GenerationQueue;
    use crate::use_cases::{create_conversation, rename_conversation, submit_message};

    fn at(millis: i64) -> Timestamp {
        Timestamp::from_unix_millis(millis)
    }

    /// The test's ports, and a conversation created for each time given,
    /// in that order.
    struct Setup {
        repository: FakeConversationRepository,
        clock: FakeClock,
        ids: Vec<ConversationId>,
    }

    fn conversations_created_at(times: &[i64]) -> Setup {
        let mut repository = FakeConversationRepository::default();
        let clock = FakeClock::default();
        let mut ids = FakeIdGenerator::default();
        let mut created = Vec::new();
        for &time in times {
            clock.set(at(time));
            let conversation =
                create_conversation(&mut repository, &clock, &mut ids, ThinkingChoice::default())
                    .unwrap();
            created.push(conversation.id());
        }
        Setup {
            repository,
            clock,
            ids: created,
        }
    }

    fn listed_ids(repository: &FakeConversationRepository) -> Vec<ConversationId> {
        list_conversations(repository)
            .unwrap()
            .into_iter()
            .map(|summary| summary.id)
            .collect()
    }

    #[test]
    fn there_is_nothing_to_list_at_first() {
        let repository = FakeConversationRepository::default();

        assert_eq!(list_conversations(&repository), Ok(vec![]));
    }

    #[test]
    fn the_most_recently_created_conversation_comes_first() {
        let setup = conversations_created_at(&[10, 20, 30]);
        let [a, b, c] = setup.ids[..] else { panic!() };

        assert_eq!(listed_ids(&setup.repository), [c, b, a]);
    }

    #[test]
    fn a_conversation_the_user_writes_in_comes_first() {
        let mut setup = conversations_created_at(&[10, 20, 30]);
        let [a, b, c] = setup.ids[..] else { panic!() };
        setup.clock.set(at(40));

        submit_message(
            &mut GenerationQueue::new(),
            &mut setup.repository,
            &setup.clock,
            a,
            "Hello",
            FakeReplyListener::default(),
        );

        assert_eq!(listed_ids(&setup.repository), [a, c, b]);
    }

    #[test]
    fn a_renamed_conversation_keeps_its_place() {
        let mut setup = conversations_created_at(&[10, 20]);
        let [a, b] = setup.ids[..] else { panic!() };
        setup.clock.set(at(30));

        rename_conversation(&mut setup.repository, a, "Renamed").unwrap();

        assert_eq!(listed_ids(&setup.repository), [b, a]);
    }

    #[test]
    fn each_summary_shows_the_title() {
        let mut setup = conversations_created_at(&[10]);
        let [a] = setup.ids[..] else { panic!() };

        rename_conversation(&mut setup.repository, a, "Renamed").unwrap();

        let summaries = list_conversations(&setup.repository).unwrap();
        assert_eq!(
            summaries[0].title.as_ref().map(Title::as_str),
            Some("Renamed")
        );
    }
}
