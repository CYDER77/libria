use std::sync::OnceLock;

use libria_application::ports::InferenceError;
use llama_cpp_2::llama_backend::LlamaBackend;
use llama_cpp_2::{LogOptions, send_logs_to_tracing};

use crate::errors::IntoPortError;

/// The llama.cpp backend, which must be started before any model is loaded.
///
/// llama.cpp is started once per process and llama-cpp-2 refuses a second
/// start, so the first call starts it and every later call, from any
/// thread and any engine, gets the same one. It is never stopped: it lives
/// as long as the process.
pub(crate) fn backend() -> Result<&'static LlamaBackend, InferenceError> {
    // The outcome is kept too: if the start ever failed, retrying would
    // fail the same way.
    static BACKEND: OnceLock<Result<LlamaBackend, InferenceError>> = OnceLock::new();
    BACKEND.get_or_init(start).as_ref().map_err(Clone::clone)
}

fn start() -> Result<LlamaBackend, InferenceError> {
    // llama.cpp writes its logs to stderr by default. Sending them to
    // `tracing` lets the app decide where they go; with no subscriber
    // installed they are dropped.
    send_logs_to_tracing(LogOptions::default());
    LlamaBackend::init().map_err(IntoPortError::into_port_error)
}

#[cfg(test)]
mod tests {
    use std::thread;

    use super::*;

    #[test]
    fn the_backend_can_be_asked_for_again_from_any_thread() {
        let first = backend();
        let others: Vec<_> = (0..4)
            .map(|_| thread::spawn(|| backend().is_ok()))
            .collect();

        assert!(first.is_ok());
        for other in others {
            assert!(other.join().unwrap(), "a later request failed");
        }
    }
}
