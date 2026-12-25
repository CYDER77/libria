use libria_application::ports::{InferenceError, NextStep, OnChunk, StopReason};
use libria_domain::ReplyPart;

use crate::limits::ReplyBudget;
use crate::reasoning::ReasoningSplitter;
use crate::text_stream::TextStream;

/// One step of the model: it reads the tokens it is given, placed from the
/// position it is given, and returns the token that comes next.
pub(crate) type NextToken<'a> = dyn FnMut(&[u32], usize) -> Result<u32, InferenceError> + 'a;

/// The tokenizer's decoder, which turns tokens into text.
pub(crate) type Decode<'a> = dyn Fn(&[u32]) -> Result<String, InferenceError> + 'a;

/// Writes the reply that follows the `prompt` tokens, handing each piece
/// of text to `on_chunk` as soon as it is complete.
///
/// `next_token` runs the model: it reads the tokens it is given, placed
/// from the position it is given, after those it read before, and returns
/// the token that comes next. It reads the whole prompt first, then each
/// token it wrote, one at a time. `decode` turns tokens into text, and
/// `splitter` tells the reasoning from the answer in it.
///
/// Stops on one of the `stop_tokens`, which is not text, once `budget` is
/// spent, or as soon as `on_chunk` says so, and returns which. The end of the
/// reasoning cannot be asked for: that answer is taken as "go on". A failure
/// of the model or of the decoder ends the reply with it.
pub(crate) fn write_reply(
    next_token: &mut NextToken<'_>,
    prompt: &[u32],
    budget: ReplyBudget,
    stop_tokens: &[u32],
    decode: &Decode<'_>,
    mut splitter: ReasoningSplitter,
    on_chunk: &mut OnChunk<'_>,
) -> Result<StopReason, InferenceError> {
    let mut text = TextStream::default();
    let mut input = prompt.to_vec();
    let mut position = 0;
    let mut end = budget.spent;
    for _ in 0..budget.tokens {
        let token = next_token(&input, position)?;
        if stop_tokens.contains(&token) {
            end = StopReason::Finished;
            break;
        }
        let pieces = splitter.push(&text.push(token, decode)?);
        if send(on_chunk, pieces) == NextStep::Stop {
            return Ok(StopReason::Cancelled);
        }
        position += input.len();
        input = vec![token];
    }
    // The reply ends here whatever the caller answers, so its answer to
    // these last pieces does not matter.
    send(on_chunk, splitter.push(&text.finish(decode)?));
    send(on_chunk, splitter.finish());
    Ok(end)
}

/// Hands pieces of text to the caller, until it says to stop.
fn send(
    on_chunk: &mut OnChunk<'_>,
    pieces: impl IntoIterator<Item = (ReplyPart, String)>,
) -> NextStep {
    for (part, text) in pieces {
        if on_chunk(part, &text) == NextStep::Stop {
            return NextStep::Stop;
        }
    }
    NextStep::GoOn
}

#[cfg(test)]
mod tests {
    use libria_domain::Reply;

    use super::*;
    use crate::reasoning::{ReasoningFormat, ReplyStart};

    /// The end token of the fake model.
    const END: u32 = 1_000;

    /// A fake model that writes `tokens` in turn, then its end token, and
    /// records what it was given to read: the tokens and their position.
    struct FakeModel {
        tokens: Vec<u32>,
        reads: Vec<(Vec<u32>, usize)>,
    }

    impl FakeModel {
        fn writing(text: &[u8]) -> Self {
            Self {
                tokens: text.iter().map(|&byte| u32::from(byte)).collect(),
                reads: Vec::new(),
            }
        }

        fn next_token(&mut self, input: &[u32], position: usize) -> Result<u32, InferenceError> {
            let written = self.reads.len();
            self.reads.push((input.to_vec(), position));
            Ok(self.tokens.get(written).copied().unwrap_or(END))
        }
    }

    /// Decodes one byte per token, as byte-level tokenizers do.
    fn bytes(tokens: &[u32]) -> Result<String, InferenceError> {
        let bytes: Vec<u8> = tokens
            .iter()
            .filter_map(|&token| u8::try_from(token).ok())
            .collect();
        Ok(String::from_utf8_lossy(&bytes).into_owned())
    }

    /// Writes a reply of at most `budget` tokens to the prompt [7, 8, 9],
    /// stopping once `stop_after` chunks have come, and returns the outcome
    /// and the chunks.
    fn write(
        model: &mut FakeModel,
        budget: usize,
        stop_after: usize,
    ) -> (Result<StopReason, InferenceError>, Vec<String>) {
        let mut chunks = Vec::new();
        let outcome = write_reply(
            &mut |input, position| model.next_token(input, position),
            &[7, 8, 9],
            budget_of(budget),
            &[END],
            &bytes,
            ReasoningSplitter::new(ReasoningFormat::Tagged, ReplyStart::Answer),
            &mut |part, chunk| {
                assert_eq!(part, ReplyPart::Answer);
                chunks.push(chunk.to_owned());
                if chunks.len() < stop_after {
                    NextStep::GoOn
                } else {
                    NextStep::Stop
                }
            },
        );
        (outcome, chunks)
    }

    /// A budget of `tokens`, spent for lack of room in a window of 64.
    fn budget_of(tokens: usize) -> ReplyBudget {
        ReplyBudget {
            tokens,
            spent: StopReason::FullContext(64),
        }
    }

    #[test]
    fn the_model_reads_the_prompt_then_each_token_it_wrote_after_it() {
        let mut model = FakeModel::writing(b"ab");

        let (outcome, chunks) = write(&mut model, 10, usize::MAX);

        assert_eq!(outcome, Ok(StopReason::Finished));
        assert_eq!(chunks, ["a", "b"]);
        assert_eq!(
            model.reads,
            [(vec![7, 8, 9], 0), (vec![97], 3), (vec![98], 4)]
        );
    }

    #[test]
    fn the_reply_ends_on_an_end_token_which_is_not_text() {
        let mut model = FakeModel::writing(b"");

        assert_eq!(
            write(&mut model, 10, usize::MAX),
            (Ok(StopReason::Finished), vec![])
        );
    }

    #[test]
    fn the_reply_ends_after_its_budget_and_the_last_token_is_not_read_back() {
        let mut model = FakeModel::writing(b"abcdef");

        let (outcome, chunks) = write(&mut model, 3, usize::MAX);

        assert_eq!(outcome, Ok(StopReason::FullContext(64)));
        assert_eq!(chunks, ["a", "b", "c"]);
        assert_eq!(model.reads.len(), 3);
    }

    #[test]
    fn the_reply_stops_as_soon_as_the_caller_says_so() {
        let mut model = FakeModel::writing(b"abcdef");

        let (outcome, chunks) = write(&mut model, 10, 2);

        assert_eq!(outcome, Ok(StopReason::Cancelled));
        assert_eq!(chunks, ["a", "b"]);
        assert_eq!(model.reads.len(), 2);
    }

    #[test]
    fn a_token_that_only_starts_a_character_hands_out_no_empty_chunk() {
        let mut model = FakeModel::writing("é!".as_bytes());

        assert_eq!(
            write(&mut model, 10, usize::MAX),
            (
                Ok(StopReason::Finished),
                vec!["é".to_owned(), "!".to_owned()]
            )
        );
    }

    #[test]
    fn a_character_left_unfinished_at_the_end_is_handed_out_as_a_replacement() {
        let mut model = FakeModel::writing(b"a\xC3");

        assert_eq!(
            write(&mut model, 2, usize::MAX),
            (
                Ok(StopReason::FullContext(64)),
                vec!["a".to_owned(), "\u{FFFD}".to_owned()]
            )
        );
    }

    #[test]
    fn a_failure_of_the_model_ends_the_reply_with_it() {
        let failure = InferenceError::EngineFailure("out of memory".to_owned());
        let mut chunks = Vec::new();

        let outcome = write_reply(
            &mut |_, _| Err(failure.clone()),
            &[7],
            budget_of(10),
            &[END],
            &bytes,
            ReasoningSplitter::new(ReasoningFormat::Tagged, ReplyStart::Answer),
            &mut |_, chunk| {
                chunks.push(chunk.to_owned());
                NextStep::GoOn
            },
        );

        assert_eq!(outcome, Err(failure));
        assert_eq!(chunks, Vec::<String>::new());
    }

    #[test]
    fn the_reasoning_is_handed_over_apart_from_the_answer() {
        let mut model = FakeModel::writing(b"<think>\nEasy.\n</think>\n\nParis.");
        let mut reply = Reply::default();

        let outcome = write_reply(
            &mut |input, position| model.next_token(input, position),
            &[7],
            budget_of(100),
            &[END],
            &bytes,
            ReasoningSplitter::new(ReasoningFormat::Tagged, ReplyStart::Unknown),
            &mut |part, chunk| {
                reply.add(part, chunk);
                // It cannot be ended here: the model goes on as it wants.
                NextStep::EndReasoning
            },
        );

        assert_eq!(outcome, Ok(StopReason::Finished));
        assert_eq!(reply.reasoning, "Easy.");
        assert_eq!(reply.answer, "Paris.");
    }

    #[test]
    fn what_was_held_back_is_handed_over_when_the_reply_ends() {
        // The start of a mark, until the model writes on.
        let mut model = FakeModel::writing(b"<thin");
        let mut reply = Reply::default();

        write_reply(
            &mut |input, position| model.next_token(input, position),
            &[7],
            budget_of(100),
            &[END],
            &bytes,
            ReasoningSplitter::new(ReasoningFormat::Tagged, ReplyStart::Unknown),
            &mut |part, chunk| {
                reply.add(part, chunk);
                NextStep::GoOn
            },
        )
        .unwrap();

        assert_eq!(reply, "<thin".into());
    }
}
