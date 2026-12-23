//! The server's own log, its standard output and error: forwarded to the
//! app's, line by line, with the last lines kept for error messages, as the
//! server gives its reasons nowhere else.

use std::collections::VecDeque;
use std::io::{self, BufRead, BufReader, Read};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

/// How many lines are kept.
const KEPT_LINES: usize = 20;

/// The longest line read at once, in bytes; a longer one comes in pieces.
const LONGEST_LINE: u64 = 8 * 1024;

/// How long an error message waits for the end of the log.
const LAST_WORDS: Duration = Duration::from_secs(1);

/// The name the server's lines have in the app's log, for `RUST_LOG`.
const TARGET: &str = "llama_server";

/// The end of what a server said.
#[derive(Debug, Default)]
pub(crate) struct LastLines {
    /// Its last lines.
    pub(crate) all: String,
    /// Those of them it logged as errors.
    pub(crate) errors: String,
}

/// A line kept.
#[derive(Debug)]
struct Line {
    message: String,
    is_error: bool,
}

/// The log of one server, read on a thread of its own until it ends.
#[derive(Debug)]
pub(crate) struct ServerLog {
    last_lines: Arc<Mutex<VecDeque<Line>>>,
    reader: JoinHandle<()>,
}

impl ServerLog {
    /// Forwards `output` as it comes, to where the calling thread's events
    /// go.
    pub(crate) fn follow(output: impl Read + Send + 'static) -> io::Result<Self> {
        let last_lines = Arc::default();
        let kept = Arc::clone(&last_lines);
        let app_log = tracing::dispatcher::get_default(Clone::clone);
        let reader = thread::Builder::new()
            .name("llama-server log".to_owned())
            .spawn(move || {
                tracing::dispatcher::with_default(&app_log, || forward(output, &kept));
            })?;
        Ok(Self { last_lines, reader })
    }

    /// The last lines, once the log has ended or after a short while: what a
    /// server says as it ends may still be on its way.
    pub(crate) fn last_lines(&self) -> LastLines {
        let asked = Instant::now();
        while !self.reader.is_finished() && asked.elapsed() < LAST_WORDS {
            thread::sleep(Duration::from_millis(5));
        }
        self.lines_so_far()
    }

    /// The last lines read, those of a server that goes on.
    pub(crate) fn lines_so_far(&self) -> LastLines {
        let lines = lock(&self.last_lines);
        let text = |lines: Vec<&Line>| {
            let messages: Vec<&str> = lines.iter().map(|line| line.message.as_str()).collect();
            messages.join("\n")
        };
        LastLines {
            all: text(lines.iter().collect()),
            errors: text(lines.iter().filter(|line| line.is_error).collect()),
        }
    }
}

/// The lines kept, even if a thread failed while it held them: they are
/// whole after each change.
fn lock(lines: &Mutex<VecDeque<Line>>) -> MutexGuard<'_, VecDeque<Line>> {
    lines.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Reads `output` to its end.
fn forward(output: impl Read, last_lines: &Mutex<VecDeque<Line>>) {
    let mut output = BufReader::new(output);
    let mut bytes = Vec::new();
    loop {
        bytes.clear();
        let read = output
            .by_ref()
            .take(LONGEST_LINE)
            .read_until(b'\n', &mut bytes);
        if !matches!(read, Ok(length) if length > 0) {
            return;
        }
        let line = String::from_utf8_lossy(&bytes);
        let line = line.trim_end();
        if line.is_empty() {
            continue;
        }
        let line = emit(line);
        let mut kept = lock(last_lines);
        if kept.len() == KEPT_LINES {
            kept.pop_front();
        }
        kept.push_back(line);
    }
}

/// Writes a line of the server in the app's log, and gives it without the
/// time and the level it starts with, `0.00.376.556 I `, which the app's
/// log has of its own.
fn emit(line: &str) -> Line {
    let (level, message) = split_level(line).unwrap_or(("I", line));
    match level {
        "E" => tracing::error!(target: TARGET, "{message}"),
        "W" => tracing::warn!(target: TARGET, "{message}"),
        "D" => tracing::debug!(target: TARGET, "{message}"),
        _ => tracing::info!(target: TARGET, "{message}"),
    }
    Line {
        message: message.to_owned(),
        is_error: level == "E",
    }
}

/// The level and the message of a line, or `None` for a line that does not
/// start with a time and a level: some are printed as they are.
fn split_level(line: &str) -> Option<(&str, &str)> {
    let (time, rest) = line.split_once(' ')?;
    let (level, message) = rest.split_once(' ')?;
    let is_time = time.bytes().all(|b| b.is_ascii_digit() || b == b'.');
    (is_time && level.len() == 1).then_some((level, message))
}

#[cfg(test)]
mod tests {
    use std::io::Write;
    use std::sync::OnceLock;

    use tracing::subscriber::NoSubscriber;
    use tracing::{Dispatch, Level};
    use tracing_subscriber::fmt::MakeWriter;

    use super::*;

    /// Where the test's events are written.
    #[derive(Clone, Default)]
    struct Captured(Arc<Mutex<Vec<u8>>>);

    impl Captured {
        fn lines(&self) -> Vec<String> {
            let bytes = self.0.lock().unwrap().clone();
            let text = String::from_utf8(bytes).unwrap();
            text.lines().map(|line| line.trim().to_owned()).collect()
        }
    }

    impl Write for Captured {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(bytes);
            Ok(bytes.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    impl MakeWriter<'_> for Captured {
        type Writer = Self;

        fn make_writer(&self) -> Self {
            self.clone()
        }
    }

    /// Has `tracing` ask every subscriber whether a line is wanted.
    ///
    /// It asks once per line of code, for the whole program, and remembers
    /// the answer. While there is only one subscriber, it asks that of the
    /// thread that meets the line first: another test's thread, which has
    /// none, would answer "never" for every test. With a second subscriber,
    /// kept for good, it asks them all, wherever the line is met.
    fn keep_a_second_subscriber() {
        static SECOND: OnceLock<Dispatch> = OnceLock::new();
        SECOND.get_or_init(|| Dispatch::new(NoSubscriber::default()));
    }

    /// Follows `output` to its end; what the app's log shows, and the lines
    /// kept.
    fn follow(output: &str) -> (Vec<String>, LastLines) {
        follow_after(|| {}, output)
    }

    /// The same, once `before` has run with the app's log in place.
    fn follow_after(before: impl FnOnce(), output: &str) -> (Vec<String>, LastLines) {
        keep_a_second_subscriber();
        let captured = Captured::default();
        let subscriber = tracing_subscriber::fmt()
            .with_max_level(Level::TRACE)
            .with_writer(captured.clone())
            .without_time()
            .with_ansi(false)
            .finish();
        let output = io::Cursor::new(output.to_owned().into_bytes());
        let last_lines = tracing::subscriber::with_default(subscriber, || {
            before();
            ServerLog::follow(output).unwrap().last_lines()
        });
        (captured.lines(), last_lines)
    }

    #[test]
    fn each_line_goes_to_the_app_s_log_with_its_level() {
        let (lines, _) = follow(
            "0.00.007.152 I srv    load_model: loading model '/m.gguf'\n\
             0.00.212.943 W load: control-looking token\n\
             0.01.000.000 E srv    load_model: failed to load model\n\
             0.01.000.001 D que    post: new task\n\
             ggml/src/ggml.c:1: GGML_ASSERT(false) failed\n",
        );

        assert_eq!(
            lines,
            [
                "INFO llama_server: srv    load_model: loading model '/m.gguf'",
                "WARN llama_server: load: control-looking token",
                "ERROR llama_server: srv    load_model: failed to load model",
                "DEBUG llama_server: que    post: new task",
                "INFO llama_server: ggml/src/ggml.c:1: GGML_ASSERT(false) failed",
            ]
        );
    }

    #[test]
    fn a_thread_without_a_log_does_not_silence_the_others() {
        // Another test meets a line of the log first. Asking `tracing` again
        // makes it so even when a line was met before this test.
        let elsewhere = || {
            let other_test = thread::spawn(|| {
                let output = io::Cursor::new("0.00.000.001 I srv    init: starting\n");
                ServerLog::follow(output).unwrap().last_lines();
                tracing::callsite::rebuild_interest_cache();
            });
            other_test.join().unwrap();
        };

        let (lines, _) = follow_after(elsewhere, "0.00.007.152 I srv    load_model: loading\n");

        assert_eq!(lines, ["INFO llama_server: srv    load_model: loading"]);
    }

    #[test]
    fn the_last_lines_are_kept_without_the_blank_ones() {
        let output: String = (1..=30).map(|n| format!("line {n}\n\n")).collect();

        let (_, last_lines) = follow(&output);

        let kept: Vec<&str> = last_lines.all.lines().collect();
        assert_eq!(kept.len(), KEPT_LINES);
        assert_eq!(kept.first(), Some(&"line 11"));
        assert_eq!(kept.last(), Some(&"line 30"));
    }

    #[test]
    fn the_errors_are_told_from_the_other_lines() {
        let (_, last_lines) = follow(
            "0.00.007.152 I load_model: general.name = E for effort\n\
             0.00.212.943 E load_model: tensor not found\n\
             a line without a level\n\
             0.01.000.000 E server_run_i: exiting\n",
        );

        assert_eq!(
            last_lines.errors,
            "load_model: tensor not found\nserver_run_i: exiting"
        );
        assert_eq!(last_lines.all.lines().count(), 4);
    }

    #[test]
    fn a_line_that_is_not_text_or_never_ends_is_still_read() {
        let captured = ServerLog::follow(io::Cursor::new(b"caf\xe9\n".to_vec())).unwrap();
        assert_eq!(captured.last_lines().all, "caf\u{FFFD}");

        let endless = io::repeat(b'x').take(3 * LONGEST_LINE);
        let captured = ServerLog::follow(endless).unwrap();
        assert_eq!(captured.last_lines().all.lines().count(), 3);
    }

    #[test]
    fn a_log_that_does_not_end_does_not_hold_the_error_message_up() {
        let (output, mut server) = io::pipe().unwrap();
        server.write_all(b"still running\n").unwrap();
        let log = ServerLog::follow(output).unwrap();

        let asked = Instant::now();
        let last_lines = log.last_lines();

        assert_eq!(last_lines.all, "still running");
        assert!(asked.elapsed() < Duration::from_secs(5));
        drop(server);
    }
}
