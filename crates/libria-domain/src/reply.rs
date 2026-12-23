/// Which part of a reply a piece of text belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReplyPart {
    /// What the model thinks before it answers. Only some models do, and
    /// the user reads it only if they ask to.
    Reasoning,
    /// What the model says to the user.
    Answer,
}

/// What the model wrote for one reply, whole or cut.
///
/// The fields are public because it is plain data: [`crate::Conversation`]
/// decides what may be kept.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Reply {
    /// What it thought first; blank for a model that does not.
    pub reasoning: String,
    /// What it answered; blank when it was cut before it began to.
    pub answer: String,
}

impl Reply {
    /// Appends `text`, the next piece the model wrote, to its part.
    pub fn add(&mut self, part: ReplyPart, text: &str) {
        match part {
            ReplyPart::Reasoning => self.reasoning.push_str(text),
            ReplyPart::Answer => self.answer.push_str(text),
        }
    }

    /// Whether neither part says anything.
    pub fn is_blank(&self) -> bool {
        self.reasoning.trim().is_empty() && self.answer.trim().is_empty()
    }
}

/// A reply that is its answer alone, as most models write.
impl From<&str> for Reply {
    fn from(answer: &str) -> Self {
        Self {
            reasoning: String::new(),
            answer: answer.to_owned(),
        }
    }
}

/// Why a reply ended before the model had finished it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Interruption {
    /// The user stopped it, or an error cut it.
    Stopped,
    /// It reached the most tokens one reply may have, this many: the model
    /// can go on with it.
    MaxTokens(u32),
    /// The conversation fills the model's context window, of this many
    /// tokens: there is no room left to go on.
    FullContext(u32),
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_piece_goes_to_the_end_of_its_part() {
        let mut reply = Reply::default();

        reply.add(ReplyPart::Reasoning, "The user");
        reply.add(ReplyPart::Reasoning, " greets me.");
        reply.add(ReplyPart::Answer, "Hello");
        reply.add(ReplyPart::Answer, "!");

        assert_eq!(reply.reasoning, "The user greets me.");
        assert_eq!(reply.answer, "Hello!");
    }

    #[test]
    fn a_text_alone_is_an_answer_without_reasoning() {
        let reply = Reply::from("Hello!");

        assert_eq!(reply.reasoning, "");
        assert_eq!(reply.answer, "Hello!");
    }

    #[test]
    fn a_reply_is_blank_when_neither_part_says_anything() {
        let thinking = Reply {
            reasoning: "Hmm".to_owned(),
            answer: String::new(),
        };

        assert!(Reply::from(" \n").is_blank());
        assert!(!Reply::from("Hello!").is_blank());
        assert!(!thinking.is_blank());
    }
}
