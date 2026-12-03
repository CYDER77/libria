use std::ops::ControlFlow;

use libria_application::ports::InferenceError;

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
/// token it wrote, one at a time. `decode` turns tokens into text.
///
/// Stops on one of the `stop_tokens`, which is not text, after `budget`
/// tokens, or as soon as `on_chunk` returns `Break`; each of these ends
/// with `Ok`. A failure of the model or of the decoder ends the reply with
/// it.
pub(crate) fn write_reply(
    next_token: &mut NextToken<'_>,
    prompt: &[u32],
    budget: usize,
    stop_tokens: &[u32],
    decode: &Decode<'_>,
    on_chunk: &mut dyn FnMut(&str) -> ControlFlow<()>,
) -> Result<(), InferenceError> {
    let mut text = TextStream::default();
    let mut input = prompt.to_vec();
    let mut position = 0;
    for _ in 0..budget {
        let token = next_token(&input, position)?;
        if stop_tokens.contains(&token) {
            break;
        }
        if send(on_chunk, &text.push(token, decode)?).is_break() {
            return Ok(());
        }
        position += input.len();
        input = vec![token];
    }
    // The stream ends here whatever the caller answers, so its answer to
    // this last piece does not matter.
    let _ = send(on_chunk, &text.finish(decode)?);
    Ok(())
}

/// Hands a piece of text to the caller. Empty pieces are skipped: a token
/// that only starts a character has no text to show yet.
fn send(on_chunk: &mut dyn FnMut(&str) -> ControlFlow<()>, piece: &str) -> ControlFlow<()> {
    if piece.is_empty() {
        ControlFlow::Continue(())
    } else {
        on_chunk(piece)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
    ) -> (Result<(), InferenceError>, Vec<String>) {
        let mut chunks = Vec::new();
        let outcome = write_reply(
            &mut |input, position| model.next_token(input, position),
            &[7, 8, 9],
            budget,
            &[END],
            &bytes,
            &mut |chunk| {
                chunks.push(chunk.to_owned());
                if chunks.len() < stop_after {
                    ControlFlow::Continue(())
                } else {
                    ControlFlow::Break(())
                }
            },
        );
        (outcome, chunks)
    }

    #[test]
    fn the_model_reads_the_prompt_then_each_token_it_wrote_after_it() {
        let mut model = FakeModel::writing(b"ab");

        let (outcome, chunks) = write(&mut model, 10, usize::MAX);

        assert_eq!(outcome, Ok(()));
        assert_eq!(chunks, ["a", "b"]);
        assert_eq!(
            model.reads,
            [(vec![7, 8, 9], 0), (vec![97], 3), (vec![98], 4)]
        );
    }

    #[test]
    fn the_reply_ends_on_an_end_token_which_is_not_text() {
        let mut model = FakeModel::writing(b"");

        assert_eq!(write(&mut model, 10, usize::MAX), (Ok(()), vec![]));
    }

    #[test]
    fn the_reply_ends_after_its_budget_and_the_last_token_is_not_read_back() {
        let mut model = FakeModel::writing(b"abcdef");

        let (outcome, chunks) = write(&mut model, 3, usize::MAX);

        assert_eq!(outcome, Ok(()));
        assert_eq!(chunks, ["a", "b", "c"]);
        assert_eq!(model.reads.len(), 3);
    }

    #[test]
    fn the_reply_stops_as_soon_as_the_caller_says_break() {
        let mut model = FakeModel::writing(b"abcdef");

        let (outcome, chunks) = write(&mut model, 10, 2);

        assert_eq!(outcome, Ok(()));
        assert_eq!(chunks, ["a", "b"]);
        assert_eq!(model.reads.len(), 2);
    }

    #[test]
    fn a_token_that_only_starts_a_character_hands_out_no_empty_chunk() {
        let mut model = FakeModel::writing("é!".as_bytes());

        assert_eq!(
            write(&mut model, 10, usize::MAX),
            (Ok(()), vec!["é".to_owned(), "!".to_owned()])
        );
    }

    #[test]
    fn a_character_left_unfinished_at_the_end_is_handed_out_as_a_replacement() {
        let mut model = FakeModel::writing(b"a\xC3");

        assert_eq!(
            write(&mut model, 2, usize::MAX),
            (Ok(()), vec!["a".to_owned(), "\u{FFFD}".to_owned()])
        );
    }

    #[test]
    fn a_failure_of_the_model_ends_the_reply_with_it() {
        let failure = InferenceError::EngineFailure("out of memory".to_owned());
        let mut chunks = Vec::new();

        let outcome = write_reply(
            &mut |_, _| Err(failure.clone()),
            &[7],
            10,
            &[END],
            &bytes,
            &mut |chunk| {
                chunks.push(chunk.to_owned());
                ControlFlow::Continue(())
            },
        );

        assert_eq!(outcome, Err(failure));
        assert_eq!(chunks, Vec::<String>::new());
    }
}
