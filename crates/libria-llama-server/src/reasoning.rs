//! The reasoning of a model, which the server gives apart from the answer
//! whatever marks the model itself uses, while the engine port has one
//! stream of text. Until the port tells them apart (task 4b.7), the
//! reasoning is put in the text between `<think>` tags, the same for every
//! model, and taken out again when the reply goes back to the server as
//! part of the conversation.

const OPEN: &str = "<think>";
const CLOSE: &str = "</think>";

/// Makes one text of a reply's reasoning and answer, piece by piece. A tag
/// goes with the piece that follows it, so there are no more pieces than
/// the model wrote.
#[derive(Debug, Default)]
pub(crate) struct ReplyText {
    reasoning: bool,
}

impl ReplyText {
    /// The text for a piece of reasoning.
    pub(crate) fn reasoning(&mut self, piece: &str) -> String {
        if self.reasoning {
            return piece.to_owned();
        }
        self.reasoning = true;
        format!("{OPEN}\n{piece}")
    }

    /// The text for a piece of the answer.
    pub(crate) fn answer(&mut self, piece: &str) -> String {
        if !self.reasoning {
            return piece.to_owned();
        }
        self.reasoning = false;
        format!("\n{CLOSE}\n\n{piece}")
    }
}

/// Splits a reply made by [`ReplyText`] into its reasoning, if any, and its
/// answer. A reply stopped while the model reasoned has an empty answer.
pub(crate) fn split(reply: &str) -> (Option<&str>, &str) {
    let Some(reasoning_first) = reply.trim_start().strip_prefix(OPEN) else {
        return (None, reply);
    };
    let (reasoning, answer) = reasoning_first
        .split_once(CLOSE)
        .unwrap_or((reasoning_first, ""));
    (Some(reasoning.trim()), answer.trim_start())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_answer_alone_is_left_as_it_is() {
        let mut text = ReplyText::default();

        assert_eq!(text.answer("Paris"), "Paris");
        assert_eq!(text.answer("."), ".");
    }

    #[test]
    fn the_reasoning_is_put_between_tags_that_go_with_the_pieces() {
        let mut text = ReplyText::default();

        assert_eq!(text.reasoning("The user"), "<think>\nThe user");
        assert_eq!(text.reasoning(" asks"), " asks");
        assert_eq!(text.answer("Paris"), "\n</think>\n\nParis");
        assert_eq!(text.answer("."), ".");
    }

    #[test]
    fn a_reply_is_split_as_it_was_made() {
        let mut text = ReplyText::default();
        let reply = [
            text.reasoning("Easy."),
            text.answer("Paris"),
            text.answer("."),
        ]
        .concat();

        assert_eq!(split(&reply), (Some("Easy."), "Paris."));
    }

    #[test]
    fn a_reply_without_reasoning_is_all_answer() {
        assert_eq!(split("Paris."), (None, "Paris."));
        // Tags the answer itself quotes are part of it.
        let quoted = "Use <think> and </think>.";
        assert_eq!(split(quoted), (None, quoted));
    }

    #[test]
    fn a_reply_stopped_while_reasoning_has_no_answer() {
        assert_eq!(split("<think>\nThe user"), (Some("The user"), ""));
    }
}
