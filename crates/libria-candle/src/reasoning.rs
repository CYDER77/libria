//! Tells what a model thinks from what it answers, by the marks it writes
//! around its reasoning. The models candle runs use `<think>` and
//! `</think>`, as DeepSeek-R1's and Qwen3's do; llama-server, which runs
//! every other format, has its own way.

use libria_domain::ReplyPart;

/// The mark before the reasoning.
pub(crate) const OPEN: &str = "<think>";
/// The mark after it.
pub(crate) const CLOSE: &str = "</think>";

/// Where the model is when it starts to write.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ReplyStart {
    /// Before anything: it opens its reasoning itself, or answers.
    Unknown,
    /// At the start of a reasoning its prompt has opened.
    Reasoning,
    /// In the middle of a reasoning cut earlier.
    CutReasoning,
    /// In its answer.
    Answer,
}

/// Splits a reply into its two parts as it is written, piece by piece.
///
/// Only a mark that comes first opens a reasoning: later ones are text the
/// model quotes. The marks and the blank lines around them are left out.
/// What may be the start of a mark, or a blank before one, is held back
/// until what follows tells.
#[derive(Debug)]
pub(crate) struct ReasoningSplitter {
    state: State,
    held: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum State {
    /// Nothing written yet but blanks, or the start of a mark.
    Undecided,
    /// In the reasoning, of which nothing was written yet.
    ReasoningStart,
    Reasoning,
    /// After the reasoning, before the first word of the answer.
    AnswerStart,
    Answer,
}

impl ReasoningSplitter {
    /// A splitter for a reply that starts at `start`.
    pub(crate) fn new(start: ReplyStart) -> Self {
        Self {
            state: match start {
                ReplyStart::Unknown => State::Undecided,
                ReplyStart::Reasoning => State::ReasoningStart,
                ReplyStart::CutReasoning => State::Reasoning,
                ReplyStart::Answer => State::Answer,
            },
            held: String::new(),
        }
    }

    /// Adds the next piece of the reply, and returns the texts now known to
    /// belong to a part, none of them empty.
    pub(crate) fn push(&mut self, piece: &str) -> Vec<(ReplyPart, String)> {
        self.held.push_str(piece);
        let mut known = Vec::new();
        // Each step settles what is held at the start, up to a mark; a
        // piece may hold several.
        while let Some(settled) = self.step() {
            known.extend(settled.filter(|(_, text)| !text.is_empty()));
        }
        known
    }

    /// Ends the reply, and returns what was still held back.
    pub(crate) fn finish(self) -> Option<(ReplyPart, String)> {
        let part = match self.state {
            State::Undecided | State::AnswerStart | State::Answer => ReplyPart::Answer,
            State::ReasoningStart | State::Reasoning => ReplyPart::Reasoning,
        };
        // Blanks around the marks belong to no part.
        let blank = self.held.trim().is_empty() && self.state != State::Undecided;
        (!self.held.is_empty() && !blank).then_some((part, self.held))
    }

    /// Settles what comes first in the text held: `None` when more text is
    /// needed to tell, else the text settled, if it belongs to a part.
    fn step(&mut self) -> Option<Option<(ReplyPart, String)>> {
        if self.held.is_empty() {
            return None;
        }
        match self.state {
            State::Undecided => {
                let text = self.held.trim_start();
                if let Some(rest) = text.strip_prefix(OPEN) {
                    self.held = rest.to_owned();
                    self.state = State::ReasoningStart;
                } else if OPEN.starts_with(text) {
                    return None;
                } else {
                    self.state = State::Answer;
                }
                Some(None)
            }
            State::ReasoningStart | State::AnswerStart => {
                self.held = self.held.trim_start().to_owned();
                if self.held.is_empty() {
                    return None;
                }
                self.state = match self.state {
                    State::AnswerStart => State::Answer,
                    _ => State::Reasoning,
                };
                Some(None)
            }
            State::Reasoning => {
                if let Some((reasoning, rest)) = self.held.split_once(CLOSE) {
                    let reasoning = reasoning.trim_end().to_owned();
                    self.held = rest.to_owned();
                    self.state = State::AnswerStart;
                    return Some(Some((ReplyPart::Reasoning, reasoning)));
                }
                let kept = self.held.split_off(sure_length(&self.held));
                let reasoning = std::mem::replace(&mut self.held, kept);
                (!reasoning.is_empty()).then_some(Some((ReplyPart::Reasoning, reasoning)))
            }
            State::Answer => Some(Some((ReplyPart::Answer, std::mem::take(&mut self.held)))),
        }
    }
}

/// How much of `reasoning`, in bytes, is not the start of the closing mark
/// nor the blanks before it.
fn sure_length(reasoning: &str) -> usize {
    let start_of_mark = (1..CLOSE.len())
        .rev()
        .find(|&length| reasoning.ends_with(&CLOSE[..length]))
        .unwrap_or(0);
    reasoning[..reasoning.len() - start_of_mark]
        .trim_end()
        .len()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The reply written in `pieces`: each piece handed over, in order.
    fn split(start: ReplyStart, pieces: &[&str]) -> Vec<(ReplyPart, String)> {
        let mut splitter = ReasoningSplitter::new(start);
        let mut handed_over = Vec::new();
        for piece in pieces {
            handed_over.extend(splitter.push(piece));
        }
        handed_over.extend(splitter.finish());
        handed_over
    }

    /// The same, one character at a time, as its two parts.
    fn split_by_character(start: ReplyStart, reply: &str) -> (String, String) {
        let characters: Vec<String> = reply.chars().map(String::from).collect();
        let pieces: Vec<&str> = characters.iter().map(String::as_str).collect();
        let (mut reasoning, mut answer) = (String::new(), String::new());
        for (part, text) in split(start, &pieces) {
            assert!(!text.is_empty());
            match part {
                ReplyPart::Reasoning => reasoning.push_str(&text),
                ReplyPart::Answer => answer.push_str(&text),
            }
        }
        (reasoning, answer)
    }

    fn parts(reasoning: &str, answer: &str) -> (String, String) {
        (reasoning.to_owned(), answer.to_owned())
    }

    #[test]
    fn each_piece_is_handed_over_at_once_with_its_part() {
        let pieces = [
            "<think>", "\n", "The", " user", ".", "\n", "</think>", "\n\n", "Par", "is",
        ];

        let expected = [
            (ReplyPart::Reasoning, "The"),
            (ReplyPart::Reasoning, " user"),
            (ReplyPart::Reasoning, "."),
            (ReplyPart::Answer, "Par"),
            (ReplyPart::Answer, "is"),
        ];
        assert_eq!(
            split(ReplyStart::Unknown, &pieces),
            expected.map(|(part, text)| (part, text.to_owned()))
        );
    }

    #[test]
    fn a_mark_is_known_even_cut_in_pieces() {
        let reply = "\n<think>\nFirst.\n\nThen 1 < 2.\n</think>\n\nParis.\n";

        assert_eq!(
            split_by_character(ReplyStart::Unknown, reply),
            parts("First.\n\nThen 1 < 2.", "Paris.\n")
        );
    }

    #[test]
    fn a_piece_may_hold_the_whole_reply() {
        assert_eq!(
            split(ReplyStart::Unknown, &["<think>Easy.</think>Paris."]),
            [
                (ReplyPart::Reasoning, "Easy.".to_owned()),
                (ReplyPart::Answer, "Paris.".to_owned()),
            ]
        );
    }

    #[test]
    fn a_reasoning_opened_by_the_prompt_needs_no_mark() {
        assert_eq!(
            split_by_character(ReplyStart::Reasoning, "\nEasy.\n</think>\n\nParis."),
            parts("Easy.", "Paris.")
        );
    }

    #[test]
    fn a_reasoning_that_goes_on_keeps_its_spaces() {
        assert_eq!(
            split_by_character(ReplyStart::CutReasoning, " is easy.\n</think>\n\nParis."),
            parts(" is easy.", "Paris.")
        );
    }

    #[test]
    fn a_reply_without_a_reasoning_is_left_as_it_is() {
        for reply in ["Paris.", " Paris", "<thinking> aloud", "", "\n"] {
            assert_eq!(
                split_by_character(ReplyStart::Unknown, reply),
                parts("", reply)
            );
        }
    }

    #[test]
    fn marks_quoted_in_an_answer_are_part_of_it() {
        let reply = "Models write <think> and </think>.";

        assert_eq!(
            split_by_character(ReplyStart::Unknown, reply),
            parts("", reply)
        );
        assert_eq!(
            split_by_character(ReplyStart::Answer, "<think>"),
            parts("", "<think>")
        );
    }

    #[test]
    fn an_empty_reasoning_is_no_reasoning() {
        assert_eq!(
            split_by_character(ReplyStart::Unknown, "<think>\n\n</think>\n\nParis."),
            parts("", "Paris.")
        );
    }

    #[test]
    fn a_reasoning_cut_before_its_end_is_all_there_is() {
        assert_eq!(
            split_by_character(ReplyStart::Unknown, "<think>\nThe user"),
            parts("The user", "")
        );
    }
}
