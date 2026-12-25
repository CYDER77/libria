//! Tells what a model thinks from what it answers, by the marks it writes
//! around its reasoning. Most use `<think>` and `</think>`, as DeepSeek-R1
//! and Qwen3 do; Muse says whom each part of its reply is for. llama-server,
//! which runs GGUF models, has its own way.

use libria_domain::ReplyPart;

/// The mark before the reasoning.
pub(crate) const OPEN: &str = "<think>";
/// The mark after it.
pub(crate) const CLOSE: &str = "</think>";

/// How a model marks its reasoning.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ReasoningFormat {
    /// Between [`OPEN`] and [`CLOSE`].
    Tagged,
    /// In messages of their own, the reasoning to the model itself and the
    /// answer to the user: Muse's ` to=self<|message|>` and
    /// ` to=user<|message|>`, which end with `<|eom|>`. The marks are special
    /// tokens, which a decoder leaves out unless told not to.
    Addressed,
}

impl ReasoningFormat {
    /// The format of the model whose chat template has this `source`: a
    /// template lays out the earlier replies as the model writes them.
    pub(crate) fn of_template(source: &str) -> Self {
        if source.contains(TO_ITSELF) {
            Self::Addressed
        } else {
            Self::Tagged
        }
    }

    /// The start of a reasoning, as the model writes it after its prompt.
    pub(crate) fn opened(self) -> String {
        match self {
            Self::Tagged => format!("{OPEN}\n"),
            Self::Addressed => TO_ITSELF.to_owned(),
        }
    }

    /// What it writes between a reasoning and the answer.
    pub(crate) fn closed(self) -> String {
        match self {
            Self::Tagged => format!("\n{CLOSE}\n\n"),
            Self::Addressed => format!("{END}{NEXT}{TO_THE_USER}"),
        }
    }

    /// What it writes before an answer it has not thought about.
    pub(crate) fn answers_at_once(self) -> &'static str {
        match self {
            Self::Tagged => "",
            Self::Addressed => TO_THE_USER,
        }
    }
}

/// How Muse starts a message to itself, then one to the user.
const TO_ITSELF: &str = " to=self<|message|>";
const TO_THE_USER: &str = " to=user<|message|>";
/// What ends the name of whom a message is for.
const MESSAGE: &str = "<|message|>";
/// What ends a message that another follows, and what begins that one.
const END: &str = "<|eom|>";
const NEXT: &str = "<|start|>assistant";
/// What ends the last one, unless the engine stops the reply there.
const END_OF_TURN: &str = "<|eot|>";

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

/// Splits a reply into its two parts as it is written, piece by piece, in
/// the format of its model.
#[derive(Debug)]
pub(crate) enum ReasoningSplitter {
    Tagged(TaggedSplitter),
    Addressed(AddressedSplitter),
}

impl ReasoningSplitter {
    /// A splitter for a reply in this `format` that starts at `start`.
    pub(crate) fn new(format: ReasoningFormat, start: ReplyStart) -> Self {
        match format {
            ReasoningFormat::Tagged => Self::Tagged(TaggedSplitter::new(start)),
            ReasoningFormat::Addressed => Self::Addressed(AddressedSplitter::new(start)),
        }
    }

    /// Adds the next piece of the reply, and returns the texts now known to
    /// belong to a part, none of them empty.
    pub(crate) fn push(&mut self, piece: &str) -> Vec<(ReplyPart, String)> {
        match self {
            Self::Tagged(splitter) => splitter.push(piece),
            Self::Addressed(splitter) => splitter.push(piece),
        }
    }

    /// Ends the reply, and returns what was still held back.
    pub(crate) fn finish(self) -> Option<(ReplyPart, String)> {
        match self {
            Self::Tagged(splitter) => splitter.finish(),
            Self::Addressed(splitter) => splitter.finish(),
        }
    }
}

/// The splitter of [`ReasoningFormat::Tagged`].
///
/// Only a mark that comes first opens a reasoning: later ones are text the
/// model quotes. The marks and the blank lines around them are left out.
/// What may be the start of a mark, or a blank before one, is held back
/// until what follows tells.
#[derive(Debug)]
pub(crate) struct TaggedSplitter {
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

impl TaggedSplitter {
    fn new(start: ReplyStart) -> Self {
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

    fn push(&mut self, piece: &str) -> Vec<(ReplyPart, String)> {
        self.held.push_str(piece);
        let mut known = Vec::new();
        // Each step settles what is held at the start, up to a mark; a
        // piece may hold several.
        while let Some(settled) = self.step() {
            known.extend(settled.filter(|(_, text)| !text.is_empty()));
        }
        known
    }

    fn finish(self) -> Option<(ReplyPart, String)> {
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

/// The splitter of [`ReasoningFormat::Addressed`]. What is not to the model
/// itself is for the user to read: the answer, and what a model says while
/// it goes on working (`commentary`).
#[derive(Debug)]
pub(crate) struct AddressedSplitter {
    /// Whom the message being written is for: unknown before its text.
    part: Option<ReplyPart>,
    held: String,
    /// Whether the answer has begun, so that another message goes under it.
    answered: bool,
}

impl AddressedSplitter {
    fn new(start: ReplyStart) -> Self {
        Self {
            part: match start {
                ReplyStart::Unknown => None,
                ReplyStart::Reasoning | ReplyStart::CutReasoning => Some(ReplyPart::Reasoning),
                ReplyStart::Answer => Some(ReplyPart::Answer),
            },
            held: String::new(),
            answered: false,
        }
    }

    fn push(&mut self, piece: &str) -> Vec<(ReplyPart, String)> {
        self.held.push_str(piece);
        let mut known = Vec::new();
        loop {
            match self.part {
                None => {
                    let Some((to, text)) = self.held.split_once(MESSAGE) else {
                        return known;
                    };
                    let part = if to.trim_end().ends_with("to=self") {
                        ReplyPart::Reasoning
                    } else {
                        ReplyPart::Answer
                    };
                    self.held = text.to_owned();
                    self.part = Some(part);
                    if part == ReplyPart::Answer && self.answered {
                        known.push((part, "\n\n".to_owned()));
                    }
                }
                Some(part) => {
                    let end = [END, END_OF_TURN]
                        .iter()
                        .filter_map(|mark| Some((self.held.find(mark)?, mark.len())))
                        .min();
                    let (sure, mark) = end.unwrap_or((sure_of(&self.held), 0));
                    let rest = self.held.split_off(sure);
                    let text = std::mem::replace(&mut self.held, rest);
                    self.answered |= part == ReplyPart::Answer && !text.is_empty();
                    if !text.is_empty() {
                        known.push((part, text));
                    }
                    if end.is_none() {
                        return known;
                    }
                    self.held.drain(..mark);
                    self.part = None;
                }
            }
        }
    }

    fn finish(self) -> Option<(ReplyPart, String)> {
        // Whom the next message was for, never said to the end: no text,
        // unless the model wrote nothing else.
        let part = match self.part {
            None if self.answered || self.held.trim_start().starts_with("to=") => return None,
            None if self.held.starts_with(NEXT) => return None,
            None => ReplyPart::Answer,
            Some(part) => part,
        };
        (!self.held.is_empty()).then_some((part, self.held))
    }
}

/// How much of the text of a message, in bytes, cannot be the start of the
/// mark that ends it.
fn sure_of(text: &str) -> usize {
    let start_of_mark = [END, END_OF_TURN]
        .iter()
        .flat_map(|mark| (1..mark.len()).map(|length| &mark[..length]))
        .filter(|start| text.ends_with(start))
        .map(str::len)
        .max();
    text.len() - start_of_mark.unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The reply written in `pieces`: each piece handed over, in order.
    fn split(start: ReplyStart, pieces: &[&str]) -> Vec<(ReplyPart, String)> {
        split_in(ReasoningFormat::Tagged, start, pieces)
    }

    fn split_in(
        format: ReasoningFormat,
        start: ReplyStart,
        pieces: &[&str],
    ) -> Vec<(ReplyPart, String)> {
        let mut splitter = ReasoningSplitter::new(format, start);
        let mut handed_over = Vec::new();
        for piece in pieces {
            handed_over.extend(splitter.push(piece));
        }
        handed_over.extend(splitter.finish());
        handed_over
    }

    /// The same, one character at a time, as its two parts.
    fn split_by_character(start: ReplyStart, reply: &str) -> (String, String) {
        by_character_in(ReasoningFormat::Tagged, start, reply)
    }

    fn by_character_in(
        format: ReasoningFormat,
        start: ReplyStart,
        reply: &str,
    ) -> (String, String) {
        let characters: Vec<String> = reply.chars().map(String::from).collect();
        let pieces: Vec<&str> = characters.iter().map(String::as_str).collect();
        let (mut reasoning, mut answer) = (String::new(), String::new());
        for (part, text) in split_in(format, start, &pieces) {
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

    const ADDRESSED: ReasoningFormat = ReasoningFormat::Addressed;

    #[test]
    fn muse_says_whom_each_part_of_its_reply_is_for() {
        let reply = " to=self<|message|>Easy.<|eom|><|start|>assistant to=user<|message|>Paris.";

        assert_eq!(
            by_character_in(ADDRESSED, ReplyStart::Unknown, reply),
            parts("Easy.", "Paris.")
        );
        // As the decoder hands it over: a mark at a time.
        let pieces = [
            " to",
            "=",
            "self",
            "<|message|>",
            "Easy",
            ".",
            "<|eom|>",
            "<|start|>",
            "assistant",
            " to",
            "=user",
            "<|message|>",
            "Par",
            "is",
        ];
        assert_eq!(
            split_in(ADDRESSED, ReplyStart::Unknown, &pieces),
            [
                (ReplyPart::Reasoning, "Easy".to_owned()),
                (ReplyPart::Reasoning, ".".to_owned()),
                (ReplyPart::Answer, "Par".to_owned()),
                (ReplyPart::Answer, "is".to_owned()),
            ]
        );
    }

    #[test]
    fn what_muse_says_while_it_works_is_read_by_the_user_too() {
        let reply = " to=commentary<|message|>I look.<|eom|><|start|>assistant to=self<|message|>\
            Hm.<|eom|><|start|>assistant to=user<|message|>Paris.<|eot|>";

        assert_eq!(
            by_character_in(ADDRESSED, ReplyStart::Unknown, reply),
            parts("Hm.", "I look.\n\nParis.")
        );
    }

    #[test]
    fn a_reply_of_muse_that_goes_on_starts_inside_its_message() {
        assert_eq!(
            by_character_in(
                ADDRESSED,
                ReplyStart::CutReasoning,
                " easy.<|eom|><|start|>assistant to=user<|message|>Paris."
            ),
            parts(" easy.", "Paris.")
        );
        assert_eq!(
            by_character_in(ADDRESSED, ReplyStart::Answer, "is, 1 <| 2."),
            parts("", "is, 1 <| 2.")
        );
    }

    #[test]
    fn a_reply_of_muse_to_nobody_is_an_answer() {
        assert_eq!(
            by_character_in(ADDRESSED, ReplyStart::Unknown, "Paris."),
            parts("", "Paris.")
        );
    }
}
