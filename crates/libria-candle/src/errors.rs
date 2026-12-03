use std::fmt::Display;

use libria_application::ports::InferenceError;

/// Turns an error of candle, met while doing `what`, into the port's
/// error.
///
/// Meant for `map_err`: `.map_err(from_candle("loading the weights"))`.
pub(crate) fn from_candle(what: &str) -> impl FnOnce(candle_core::Error) -> InferenceError {
    let what = what.to_owned();
    move |error| match innermost(&error) {
        // A weights file the system could not open or map.
        candle_core::Error::Io(_) => InferenceError::ModelNotFound,
        // The architecture asked for a weight that no file holds.
        candle_core::Error::CannotFindTensor { .. } => InferenceError::IncompleteModel,
        _ => failure(&what, error),
    }
}

/// The error itself, without the path, backtrace or context that candle
/// wraps around it.
fn innermost(error: &candle_core::Error) -> &candle_core::Error {
    match error {
        candle_core::Error::WithPath { inner, .. }
        | candle_core::Error::WithBacktrace { inner, .. }
        | candle_core::Error::Context { inner, .. } => innermost(inner),
        other => other,
    }
}

/// A generic engine failure that says what was being done and keeps the
/// library's own message, for the logs.
pub(crate) fn failure(what: &str, error: impl Display) -> InferenceError {
    InferenceError::EngineFailure(format!("{what}: {error}"))
}

#[cfg(test)]
mod tests {
    use std::io;
    use std::path::Path;

    use super::*;

    fn assert_engine_failure_mentioning(error: InferenceError, texts: &[&str]) {
        match error {
            InferenceError::EngineFailure(message) => {
                for text in texts {
                    assert!(message.contains(text), "{message:?} lacks {text:?}");
                }
            }
            other => panic!("expected an engine failure, got {other:?}"),
        }
    }

    #[test]
    fn a_weights_file_that_cannot_be_read_is_a_model_not_found() {
        let error = candle_core::Error::Io(io::Error::from(io::ErrorKind::PermissionDenied))
            .with_path(Path::new("/models/x/model.safetensors"));

        assert_eq!(
            from_candle("loading the weights")(error),
            InferenceError::ModelNotFound
        );
    }

    #[test]
    fn a_weight_the_architecture_needs_but_the_files_lack_is_an_incomplete_model() {
        let error = candle_core::Error::CannotFindTensor {
            path: "model.layers.3.mlp.up_proj.weight".to_owned(),
        }
        .bt();

        assert_eq!(
            from_candle("loading the weights")(error),
            InferenceError::IncompleteModel
        );
    }

    #[test]
    fn any_other_candle_error_is_an_engine_failure_saying_what_failed() {
        let error = candle_core::Error::Msg("shape mismatch for lm_head.weight".to_owned());

        assert_engine_failure_mentioning(
            from_candle("loading the weights")(error),
            &["loading the weights", "shape mismatch for lm_head.weight"],
        );
    }

    #[test]
    fn a_generic_failure_keeps_what_was_done_and_the_library_message() {
        assert_engine_failure_mentioning(
            failure("tokenizer.json cannot be read", "expected value at line 1"),
            &["tokenizer.json cannot be read", "expected value at line 1"],
        );
    }
}
