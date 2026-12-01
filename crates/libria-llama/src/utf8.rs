/// Turns the bytes of successive tokens into text.
///
/// A token is a run of bytes, not of characters: one token can end in the
/// middle of a multi-byte UTF-8 character ("é" is 2 bytes, most emoji 4),
/// and the next token holds the rest. This buffer keeps such an unfinished
/// character back until its last byte arrives, so every piece of text it
/// hands out is valid and no character is ever cut in two.
#[derive(Debug, Default)]
pub(crate) struct Utf8Stream {
    /// Bytes received but not handed out yet: at most the first 3 bytes of
    /// a character whose end is still to come.
    pending: Vec<u8>,
}

impl Utf8Stream {
    /// Adds the bytes of one token and returns the text that is now
    /// complete, which is empty when the token only started a character.
    pub(crate) fn push(&mut self, bytes: &[u8]) -> String {
        self.pending.extend_from_slice(bytes);
        let complete = self.pending.len() - unfinished_tail_len(&self.pending);
        // Lossy decoding only alters bytes that can never form a character,
        // which it replaces with U+FFFD; an unfinished end is kept back above.
        let text = String::from_utf8_lossy(&self.pending[..complete]).into_owned();
        self.pending.drain(..complete);
        text
    }

    /// Ends the stream and returns what is left. An unfinished character
    /// can no longer be completed, so it becomes U+FFFD instead of being
    /// silently dropped.
    pub(crate) fn finish(self) -> String {
        String::from_utf8_lossy(&self.pending).into_owned()
    }
}

/// How many bytes at the end of `bytes` begin a character that a later
/// token may still finish: 0 when the bytes end on a whole character or on
/// bytes that can never become one.
fn unfinished_tail_len(bytes: &[u8]) -> usize {
    // `utf8_chunks` splits the bytes into valid text and invalid runs; only
    // the run at the very end can be a character cut short.
    let Some(last_chunk) = bytes.utf8_chunks().last() else {
        return 0;
    };
    let tail = last_chunk.invalid();
    match std::str::from_utf8(tail) {
        // No error length means the input ended in the middle of a
        // character, rather than holding a byte that is wrong in itself.
        Err(error) if error.error_len().is_none() => tail.len(),
        _ => 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Pushes each token in turn and collects what the stream hands out
    /// after each one.
    fn push_all(tokens: &[&[u8]]) -> Vec<String> {
        let mut stream = Utf8Stream::default();
        tokens.iter().map(|token| stream.push(token)).collect()
    }

    #[test]
    fn plain_ascii_comes_out_at_once() {
        assert_eq!(push_all(&[b"Hello", b" world"]), ["Hello", " world"]);
    }

    #[test]
    fn an_accent_split_between_two_tokens_comes_out_whole() {
        let e_acute = "é".as_bytes();

        assert_eq!(
            push_all(&[b"caf", &e_acute[..1], &e_acute[1..]]),
            ["caf", "", "é"]
        );
    }

    #[test]
    fn an_emoji_split_at_every_byte_comes_out_with_its_last_byte() {
        let emoji = "😀".as_bytes();

        assert_eq!(
            push_all(&[&emoji[..1], &emoji[1..2], &emoji[2..3], &emoji[3..]]),
            ["", "", "", "😀"]
        );
    }

    #[test]
    fn text_before_an_unfinished_character_is_not_held_back() {
        let e_acute = "é".as_bytes();

        assert_eq!(
            push_all(&[&[b'd', e_acute[0]], &[e_acute[1], b't']]),
            ["d", "ét"]
        );
    }

    #[test]
    fn bytes_that_can_never_form_a_character_become_a_replacement_character() {
        assert_eq!(push_all(&[b"a\xFFb"]), ["a\u{FFFD}b"]);
    }

    #[test]
    fn a_character_start_followed_by_plain_text_becomes_a_replacement_character() {
        assert_eq!(push_all(&[b"\xC3", b"a"]), ["", "\u{FFFD}a"]);
    }

    #[test]
    fn finishing_flushes_an_unfinished_character_as_a_replacement_character() {
        let mut stream = Utf8Stream::default();
        stream.push(b"ok\xF0\x9F");

        assert_eq!(stream.finish(), "\u{FFFD}");
    }

    #[test]
    fn finishing_after_complete_text_returns_nothing() {
        let mut stream = Utf8Stream::default();
        stream.push("déjà".as_bytes());

        assert_eq!(stream.finish(), "");
    }
}
