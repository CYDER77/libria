use libria_domain::ConversationId;
use uuid::Uuid;

use crate::ports::IdGenerator;

/// Hands out predictable ids: the UUIDs numbered 1, 2, 3 and so on.
#[derive(Debug, Default)]
pub struct FakeIdGenerator {
    handed_out: u128,
}

impl IdGenerator for FakeIdGenerator {
    fn new_conversation_id(&mut self) -> ConversationId {
        self.handed_out += 1;
        ConversationId::from_uuid(Uuid::from_u128(self.handed_out))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_hands_out_numbered_ids_starting_at_one() {
        let mut ids = FakeIdGenerator::default();

        let first = ids.new_conversation_id();
        let second = ids.new_conversation_id();

        assert_eq!(first, ConversationId::from_uuid(Uuid::from_u128(1)));
        assert_eq!(second, ConversationId::from_uuid(Uuid::from_u128(2)));
    }
}
