//! The reply's stream: server-sent events, lines of text where `data:`
//! carries a piece of the reply as JSON and a line starting with `:` is
//! only a sign of life.

use std::io::{self, BufRead};

use serde::Deserialize;

/// One event of a reply.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ReplyEvent {
    /// A piece of the reply.
    Piece(Piece),
    /// The reply is complete.
    Done,
    /// The server failed in the middle of the reply; its reason.
    Failed(String),
}

/// A piece of a reply, either of its texts possibly empty.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Piece {
    /// The reply's own name, by which the server is asked to change it.
    pub(crate) id: String,
    /// Of the model's reasoning.
    pub(crate) reasoning: String,
    /// Of its answer.
    pub(crate) answer: String,
    /// The server stopped the model here, after this many tokens; it gives
    /// one name to every limit.
    pub(crate) cut_after: Option<u32>,
}

/// An error as the server states it, alone or in a stream.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
pub(crate) struct ServerError {
    /// What went wrong, in English.
    #[serde(default)]
    pub(crate) message: String,
    /// Its kind, such as `exceed_context_size_error`.
    #[serde(default, rename = "type")]
    pub(crate) kind: String,
}

/// Reads the next event of the stream, or `None` when the stream ends.
pub(crate) fn next_event(stream: &mut impl BufRead) -> io::Result<Option<ReplyEvent>> {
    let mut line = Vec::new();
    loop {
        line.clear();
        stream.read_until(b'\n', &mut line)?;
        // A line without its end: the stream was cut there.
        if !line.ends_with(b"\n") {
            return Ok(None);
        }
        // The server writes each event on one line. The other lines are
        // empty, or signs of life.
        if let Some(data) = line.strip_prefix(b"data:") {
            return parse(data.trim_ascii()).map(Some);
        }
    }
}

fn parse(data: &[u8]) -> io::Result<ReplyEvent> {
    if data == b"[DONE]" {
        return Ok(ReplyEvent::Done);
    }
    let chunk: Chunk = serde_json::from_slice(data)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    if let Some(error) = chunk.error {
        return Ok(ReplyEvent::Failed(error.message));
    }
    // One reply is asked for, so there is one choice.
    let choice = chunk.choices.into_iter().next().unwrap_or_default();
    let cut = choice.finish_reason.as_deref() == Some(CUT);
    Ok(ReplyEvent::Piece(Piece {
        id: chunk.id,
        reasoning: choice.delta.reasoning_content.unwrap_or_default(),
        answer: choice.delta.content.unwrap_or_default(),
        cut_after: cut.then_some(chunk.timings.predicted_n),
    }))
}

/// Why a reply that a limit ended has finished.
const CUT: &str = "length";

/// The JSON of an event, without what LibrIA has no use for.
#[derive(Debug, Deserialize)]
struct Chunk {
    #[serde(default)]
    id: String,
    #[serde(default)]
    choices: Vec<Choice>,
    #[serde(default)]
    timings: Timings,
    error: Option<ServerError>,
}

#[derive(Debug, Default, Deserialize)]
struct Choice {
    #[serde(default)]
    delta: Delta,
    finish_reason: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
struct Timings {
    /// How many tokens the model wrote.
    #[serde(default)]
    predicted_n: u32,
}

#[derive(Debug, Default, Deserialize)]
struct Delta {
    content: Option<String>,
    reasoning_content: Option<String>,
}

/// The error in the body of an answer that is not a stream, if it states
/// one as expected.
pub(crate) fn error_in(body: &str) -> Option<ServerError> {
    #[derive(Deserialize)]
    struct Body {
        error: ServerError,
    }
    let body: Body = serde_json::from_str(body).ok()?;
    Some(body.error)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn events(stream: &str) -> Vec<ReplyEvent> {
        let mut stream = stream.as_bytes();
        let mut events = Vec::new();
        while let Some(event) = next_event(&mut stream).unwrap() {
            events.push(event);
        }
        events
    }

    fn piece(reasoning: &str, answer: &str) -> ReplyEvent {
        ReplyEvent::Piece(Piece {
            id: "chatcmpl-a1".to_owned(),
            reasoning: reasoning.to_owned(),
            answer: answer.to_owned(),
            cut_after: None,
        })
    }

    #[test]
    fn a_reply_as_the_server_writes_it_is_read_piece_by_piece() {
        // Taken from build b13368, the fields LibrIA ignores shortened.
        let stream = concat!(
            ":\n\n",
            "data: {\"choices\":[{\"finish_reason\":null,\"index\":0,\"delta\":{\"role\":\"assistant\",\"content\":null}}],\"created\":1,\"id\":\"chatcmpl-a1\"}\n\n",
            "data: {\"choices\":[{\"finish_reason\":null,\"index\":0,\"delta\":{\"reasoning_content\":\"Easy.\"}}],\"id\":\"chatcmpl-a1\"}\n\n",
            ":\n\n",
            "data: {\"choices\":[{\"finish_reason\":null,\"index\":0,\"delta\":{\"content\":\"À Paris\"}}],\"id\":\"chatcmpl-a1\"}\n\n",
            "data: {\"choices\":[{\"finish_reason\":\"stop\",\"index\":0,\"delta\":{}}],\"id\":\"chatcmpl-a1\",\"timings\":{\"cache_n\":0,\"predicted_n\":3}}\n\n",
            "data: [DONE]\n\n",
        );

        assert_eq!(
            events(stream),
            [
                piece("", ""),
                piece("Easy.", ""),
                piece("", "À Paris"),
                piece("", ""),
                ReplyEvent::Done,
            ]
        );
    }

    #[test]
    fn a_reply_ended_by_a_limit_says_after_how_many_tokens() {
        let stream = "data: {\"choices\":[{\"finish_reason\":\"length\",\"index\":0,\"delta\":{}}],\"id\":\"chatcmpl-a1\",\"timings\":{\"predicted_n\":466}}\n\n";

        let cut = Piece {
            id: "chatcmpl-a1".to_owned(),
            cut_after: Some(466),
            ..Piece::default()
        };
        assert_eq!(events(stream), [ReplyEvent::Piece(cut)]);
    }

    #[test]
    fn a_failure_in_the_middle_of_a_reply_gives_its_reason() {
        let stream = "data: {\"error\":{\"code\":500,\"message\":\"Compute error.\",\"type\":\"server_error\"}}\n\n";

        assert_eq!(
            events(stream),
            [ReplyEvent::Failed("Compute error.".to_owned())]
        );
    }

    #[test]
    fn an_event_that_cannot_be_read_is_an_error_not_a_silence() {
        let error = next_event(&mut "data: {\"choices\": oops\n\n".as_bytes()).unwrap_err();

        assert_eq!(error.kind(), io::ErrorKind::InvalidData);
    }

    #[test]
    fn a_stream_cut_in_the_middle_of_a_line_ends_there() {
        assert_eq!(events("data: {\"choi"), []);
    }

    #[test]
    fn an_error_alone_gives_its_kind_and_its_message() {
        let body = r#"{"error":{"code":400,"message":"too long","type":"exceed_context_size_error","n_ctx":512}}"#;

        let error = error_in(body).unwrap();

        assert_eq!(error.kind, "exceed_context_size_error");
        assert_eq!(error.message, "too long");
        assert_eq!(error_in("<html>Not found</html>"), None);
    }
}
