/// The character a decoder writes for bytes that do not form one, such
/// as the first byte of an accent whose second byte is still to come.
const REPLACEMENT: char = '\u{FFFD}';

/// Turns the tokens of a reply into text, one token at a time, through
/// the tokenizer's decoder.
///
/// A token is not always a whole piece of text. In byte-level tokenizers
/// (GPT-2, Qwen) a token is a byte, and an accent or an emoji takes
/// several; the decoder writes U+FFFD for a character not finished yet,
/// so the stream keeps the tokens back until it is. And decoders such as
/// SentencePiece's drop the space before the first word they decode, so
/// the stream decodes each new token after the ones just handed out, as
/// it would sit in the whole reply, and hands out only what it adds.
#[derive(Debug, Default)]
pub(crate) struct TextStream {
    tokens: Vec<u32>,
    /// Where the tokens handed out last begin: they are decoded again
    /// before the new ones, as their context.
    context_start: usize,
    /// Where the tokens not handed out yet begin.
    pending_start: usize,
}

impl TextStream {
    /// Adds one token and returns the text that is now complete: empty
    /// when the token only started a character, or is a control token.
    pub(crate) fn push<E>(
        &mut self,
        token: u32,
        decode: impl Fn(&[u32]) -> Result<String, E>,
    ) -> Result<String, E> {
        self.tokens.push(token);
        let (context, text) = self.decode_pending(decode)?;
        // An unfinished character at the end: wait for its next bytes. A
        // byte that can never form one is handed out with what follows.
        if text.ends_with(REPLACEMENT) {
            return Ok(String::new());
        }
        self.context_start = self.pending_start;
        self.pending_start = self.tokens.len();
        Ok(added_text(&context, &text))
    }

    /// Ends the stream and returns what is left. An unfinished character
    /// can no longer be completed, so it stays U+FFFD instead of being
    /// silently dropped.
    pub(crate) fn finish<E>(
        self,
        decode: impl Fn(&[u32]) -> Result<String, E>,
    ) -> Result<String, E> {
        let (context, text) = self.decode_pending(decode)?;
        Ok(added_text(&context, &text))
    }

    /// The text of the context tokens alone, then followed by the pending
    /// ones.
    fn decode_pending<E>(
        &self,
        decode: impl Fn(&[u32]) -> Result<String, E>,
    ) -> Result<(String, String), E> {
        let context = decode(&self.tokens[self.context_start..self.pending_start])?;
        let text = decode(&self.tokens[self.context_start..])?;
        Ok((context, text))
    }
}

/// What `text` adds after `context`. A decoder that rewrites the context
/// once more tokens follow it adds nothing that can be told apart, so
/// nothing is handed out rather than a cut character.
fn added_text(context: &str, text: &str) -> String {
    text.get(context.len()..).unwrap_or_default().to_owned()
}

#[cfg(test)]
mod tests {
    use std::convert::Infallible;

    use super::*;

    /// A byte-level decoder, like GPT-2's or Qwen's: each token is one
    /// byte, and bytes that do not form a character yet decode to U+FFFD.
    fn bytes(tokens: &[u32]) -> Result<String, Infallible> {
        let bytes: Vec<u8> = tokens.iter().map(|&token| token as u8).collect();
        Ok(String::from_utf8_lossy(&bytes).into_owned())
    }

    /// The tokens of `text`, one per byte.
    fn byte_tokens(text: &[u8]) -> Vec<u32> {
        text.iter().map(|&byte| u32::from(byte)).collect()
    }

    /// A word-level decoder like SentencePiece's: each token is a word
    /// that starts with a space, except the very first word decoded.
    fn words(tokens: &[u32]) -> Result<String, Infallible> {
        const WORDS: [&str; 4] = ["Paris", "is", "a", "city"];
        let text: String = tokens
            .iter()
            .map(|&token| format!(" {}", WORDS[token as usize]))
            .collect();
        Ok(text.strip_prefix(' ').unwrap_or(&text).to_owned())
    }

    fn push_all(
        tokens: &[u32],
        decode: impl Fn(&[u32]) -> Result<String, Infallible> + Copy,
    ) -> Vec<String> {
        let mut stream = TextStream::default();
        tokens
            .iter()
            .map(|&token| stream.push(token, decode).unwrap())
            .collect()
    }

    #[test]
    fn plain_ascii_comes_out_at_once() {
        assert_eq!(push_all(&byte_tokens(b"Hi!"), bytes), ["H", "i", "!"]);
    }

    #[test]
    fn an_accent_split_between_two_tokens_comes_out_whole() {
        assert_eq!(
            push_all(&byte_tokens("café".as_bytes()), bytes),
            ["c", "a", "f", "", "é"]
        );
    }

    #[test]
    fn an_emoji_split_at_every_byte_comes_out_with_its_last_byte() {
        assert_eq!(
            push_all(&byte_tokens("😀".as_bytes()), bytes),
            ["", "", "", "😀"]
        );
    }

    #[test]
    fn each_word_keeps_the_space_before_it() {
        // Decoded alone, "is" would lose its space: the stream decodes each
        // token after the one before it, as in the middle of the reply.
        assert_eq!(
            push_all(&[0, 1, 2, 3], words),
            ["Paris", " is", " a", " city"]
        );
    }

    #[test]
    fn bytes_that_can_never_form_a_character_become_a_replacement_character() {
        assert_eq!(
            push_all(&byte_tokens(b"a\xFFb"), bytes),
            ["a", "", "\u{FFFD}b"]
        );
    }

    #[test]
    fn finishing_flushes_an_unfinished_character_as_a_replacement_character() {
        let mut stream = TextStream::default();
        for token in byte_tokens(b"ok\xF0\x9F") {
            stream.push(token, bytes).unwrap();
        }

        assert_eq!(stream.finish(bytes).unwrap(), "\u{FFFD}");
    }

    #[test]
    fn finishing_after_complete_text_returns_nothing() {
        let mut stream = TextStream::default();
        for token in byte_tokens("déjà".as_bytes()) {
            stream.push(token, bytes).unwrap();
        }

        assert_eq!(stream.finish(bytes).unwrap(), "");
    }

    #[test]
    fn finishing_an_empty_stream_returns_nothing() {
        assert_eq!(TextStream::default().finish(bytes).unwrap(), "");
    }
}
