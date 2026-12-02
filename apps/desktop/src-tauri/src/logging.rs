//! Where the app's log goes: the standard error output, through `tracing`.
//!
//! llama.cpp's own messages arrive in the same log (libria-llama forwards
//! them to `tracing`). That is where the real reason a model failed to load
//! is written, since the error code shown to the user cannot carry it.

use std::io::{self, IsTerminal};

use tracing::Subscriber;
use tracing_subscriber::EnvFilter;
use tracing_subscriber::filter::ParseError;
use tracing_subscriber::fmt::MakeWriter;

/// What the log keeps when RUST_LOG does not say: warnings and errors.
/// llama.cpp's informational messages fill a screen at every model load,
/// so they are left out unless asked for (`RUST_LOG=info`).
const DEFAULT_DIRECTIVES: &str = "warn";

/// Sends the log to the standard error output, filtered by RUST_LOG
/// (warnings and errors when it is unset). Call it once, at start-up.
pub fn init() {
    let rust_log = std::env::var("RUST_LOG").ok();
    let (filter, refused) = filter(rust_log.as_deref());
    // Colours help in a terminal but would litter a file with escape codes.
    let ansi = io::stderr().is_terminal();
    if let Err(error) =
        tracing::subscriber::set_global_default(subscriber(filter, io::stderr, ansi))
    {
        // Only happens if something installed a logger first; it keeps the log.
        eprintln!("libria: the log could not be set up: {error}");
    }
    if let Some(reason) = refused {
        tracing::warn!("RUST_LOG ignored ({reason}); keeping warnings and errors only");
    }
}

/// The filter RUST_LOG asks for, or the default one when it is unset. An
/// invalid RUST_LOG gives the default filter and the reason it was refused.
fn filter(rust_log: Option<&str>) -> (EnvFilter, Option<ParseError>) {
    match rust_log.map(EnvFilter::try_new) {
        Some(Ok(filter)) => (filter, None),
        Some(Err(reason)) => (default_filter(), Some(reason)),
        None => (default_filter(), None),
    }
}

fn default_filter() -> EnvFilter {
    EnvFilter::new(DEFAULT_DIRECTIVES)
}

/// A subscriber that writes the events `filter` lets through to `writer`,
/// in colour when `ansi` is set.
fn subscriber<W>(filter: EnvFilter, writer: W, ansi: bool) -> impl Subscriber + Send + Sync
where
    W: for<'writer> MakeWriter<'writer> + Send + Sync + 'static,
{
    tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_writer(writer)
        .with_ansi(ansi)
        .finish()
}

/// Lets tests read what was logged.
#[cfg(test)]
pub(crate) mod capture {
    use std::io;
    use std::sync::{Arc, Mutex};

    /// Runs `action` with the default filter and the log kept in memory,
    /// and returns what was written. Only events of the calling thread
    /// are caught.
    pub(crate) fn log_of(action: impl FnOnce()) -> String {
        let memory = Memory::default();
        let writer = memory.clone();
        let (filter, _) = super::filter(None);
        let subscriber = super::subscriber(filter, move || writer.clone(), false);
        tracing::subscriber::with_default(subscriber, || {
            // `tracing` remembers, for each log line, whether any subscriber
            // wants it. A line first met by another test's thread before
            // this subscriber existed may be marked as wanted by none, and
            // then skipped here: asking again makes this subscriber count.
            tracing::callsite::rebuild_interest_cache();
            action();
        });
        memory.text()
    }

    /// A log destination in memory, shared by every clone.
    #[derive(Clone, Default)]
    struct Memory(Arc<Mutex<Vec<u8>>>);

    impl Memory {
        fn text(&self) -> String {
            String::from_utf8_lossy(&self.0.lock().unwrap()).into_owned()
        }
    }

    impl io::Write for Memory {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            self.0.lock().unwrap().write(bytes)
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use libria_application::ports::InferenceEngine;
    use libria_domain::{ModelDescriptor, ModelFormat};
    use libria_llama::{LlamaEngine, LlamaSettings};
    use tracing::level_filters::LevelFilter;

    use super::capture::log_of;
    use super::*;

    #[test]
    fn without_rust_log_warnings_and_errors_are_kept() {
        let (filter, refused) = filter(None);

        assert_eq!(filter.max_level_hint(), Some(LevelFilter::WARN));
        assert!(refused.is_none());
    }

    #[test]
    fn rust_log_can_ask_for_more_detail() {
        let (filter, refused) = filter(Some("debug"));

        assert_eq!(filter.max_level_hint(), Some(LevelFilter::DEBUG));
        assert!(refused.is_none());
    }

    #[test]
    fn an_invalid_rust_log_gives_the_default_filter_and_the_reason() {
        let (filter, refused) = filter(Some("libria=loud"));

        assert_eq!(filter.max_level_hint(), Some(LevelFilter::WARN));
        assert!(refused.is_some());
    }

    #[test]
    fn warnings_are_written_and_information_is_not_by_default() {
        let log = log_of(|| {
            tracing::warn!("disk almost full");
            tracing::info!("model metadata");
        });

        assert!(log.contains("disk almost full"), "log: {log:?}");
        assert!(!log.contains("model metadata"), "log: {log:?}");
    }

    /// A file in the system's temporary folder, deleted when dropped.
    struct TempFile(PathBuf);

    impl Drop for TempFile {
        fn drop(&mut self) {
            // A leftover file in the temporary folder is harmless.
            let _ = std::fs::remove_file(&self.0);
        }
    }

    #[test]
    fn the_reason_llama_cpp_gives_for_refusing_a_model_file_is_logged() {
        // A GGUF signature followed by a version that does not exist.
        let path = std::env::temp_dir().join(format!(
            "libria-desktop-{}-damaged.gguf",
            std::process::id()
        ));
        std::fs::write(&path, b"GGUF\0\0\0\0").unwrap();
        let file = TempFile(path);
        let model = ModelDescriptor::new("Damaged", &file.0, ModelFormat::Gguf).unwrap();

        let log = log_of(|| {
            let mut engine = LlamaEngine::new(LlamaSettings::default());
            assert!(engine.load_model(&model).is_err());
        });

        // Only llama.cpp names the file in its errors (today: "bad GGUF
        // version: 0" then "failed to load model from <path>").
        assert!(log.contains("ERROR"), "log: {log:?}");
        assert!(log.contains(&file.0.display().to_string()), "log: {log:?}");
    }
}
