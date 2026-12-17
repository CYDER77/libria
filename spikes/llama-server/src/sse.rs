//! Reads a streamed /v1/chat/completions answer (server-sent events) and
//! sums it up.

use std::collections::{BTreeSet, VecDeque};
use std::io::{BufRead, BufReader};
use std::ops::ControlFlow;
use std::time::{Duration, Instant};

use serde_json::Value;

use crate::server::Server;

/// What one streamed answer was made of.
#[derive(Debug, Default)]
pub struct Summary {
    pub status: u16,
    pub error_body: String,
    pub id: Option<String>,
    pub first_chunk: Option<Duration>,
    pub first_reasoning: Option<Duration>,
    pub first_content: Option<Duration>,
    pub reasoning: String,
    pub content: String,
    pub reasoning_chunks: usize,
    pub content_chunks: usize,
    pub chunks: usize,
    pub finish_reason: Option<String>,
    pub timings: Option<Value>,
    pub usage: Option<Value>,
    pub raw_head: Vec<String>,
    pub raw_tail: VecDeque<String>,
    pub comments: usize,
    pub done_marker: bool,
    pub stopped_early: bool,
    pub elapsed: Duration,
    /// Every key met in a delta, to see what else the server sends.
    pub delta_keys: BTreeSet<String>,
    pub top_keys: BTreeSet<String>,
}

/// Streams one chat request. `on_chunk` sees the summary so far after
/// each event and can stop reading, which closes the connection.
pub fn stream_chat(
    server: &Server,
    body: &Value,
    mut on_chunk: impl FnMut(&Summary) -> ControlFlow<()>,
) -> Result<Summary, String> {
    let started = Instant::now();
    let mut summary = Summary::default();
    let (status, reader) = server.post_stream("/v1/chat/completions", body)?;
    summary.status = status;
    let mut lines = BufReader::new(reader).lines();
    if status != 200 {
        summary.error_body = lines.map_while(Result::ok).collect::<Vec<_>>().join("\n");
        summary.elapsed = started.elapsed();
        return Ok(summary);
    }
    while let Some(line) = lines.next() {
        let line = line.map_err(|e| format!("read: {e}"))?;
        if line.is_empty() {
            continue;
        }
        if summary.raw_head.len() < 4 {
            summary.raw_head.push(line.clone());
        }
        summary.raw_tail.push_back(line.clone());
        if summary.raw_tail.len() > 4 {
            summary.raw_tail.pop_front();
        }
        if line.starts_with(':') {
            summary.comments += 1;
            continue;
        }
        let Some(data) = line.strip_prefix("data: ") else {
            continue;
        };
        if data == "[DONE]" {
            summary.done_marker = true;
            break;
        }
        let event: Value = serde_json::from_str(data).map_err(|e| format!("json: {e}"))?;
        absorb(&mut summary, &event, started.elapsed());
        if on_chunk(&summary).is_break() {
            summary.stopped_early = true;
            break;
        }
    }
    // Dropping the reader here closes the connection.
    drop(lines);
    summary.elapsed = started.elapsed();
    Ok(summary)
}

fn absorb(summary: &mut Summary, event: &Value, at: Duration) {
    summary.chunks += 1;
    summary.first_chunk.get_or_insert(at);
    if let Some(object) = event.as_object() {
        summary.top_keys.extend(object.keys().cloned());
    }
    if let Some(id) = event["id"].as_str() {
        summary.id.get_or_insert_with(|| id.to_string());
    }
    if !event["timings"].is_null() {
        summary.timings = Some(event["timings"].clone());
    }
    if !event["usage"].is_null() {
        summary.usage = Some(event["usage"].clone());
    }
    let choice = &event["choices"][0];
    if let Some(reason) = choice["finish_reason"].as_str() {
        summary.finish_reason = Some(reason.to_string());
    }
    let delta = &choice["delta"];
    if let Some(object) = delta.as_object() {
        summary.delta_keys.extend(object.keys().cloned());
    }
    if let Some(text) = delta["reasoning_content"].as_str() {
        summary.first_reasoning.get_or_insert(at);
        summary.reasoning.push_str(text);
        summary.reasoning_chunks += 1;
    }
    if let Some(text) = delta["content"].as_str() {
        summary.first_content.get_or_insert(at);
        summary.content.push_str(text);
        summary.content_chunks += 1;
    }
}

pub fn ms(duration: Option<Duration>) -> String {
    match duration {
        Some(d) => format!("{} ms", d.as_millis()),
        None => "-".to_string(),
    }
}

/// The start of a text on one line, for printing.
pub fn excerpt(text: &str, chars: usize) -> String {
    let flat: String = text.replace('\n', "⏎");
    if flat.chars().count() <= chars {
        flat
    } else {
        format!("{}…", flat.chars().take(chars).collect::<String>())
    }
}
