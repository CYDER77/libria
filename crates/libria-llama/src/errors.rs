use libria_application::ports::InferenceError;
use llama_cpp_2::llama_batch::BatchAddError;
use llama_cpp_2::{
    ApplyChatTemplateError, ChatTemplateError, DecodeError, LlamaContextLoadError, LlamaCppError,
    LlamaModelLoadError, NewLlamaChatMessageError,
};

/// Turns an error of llama-cpp-2 into the port's error, so that no llama
/// type ever leaves this crate.
// A trait of our own rather than `From` impls: Rust's orphan rule forbids
// implementing a trait we do not own (`From`) between two types we do not
// own (llama's errors and the port's error).
pub(crate) trait IntoPortError {
    /// The port error that best tells the caller what went wrong.
    fn into_port_error(self) -> InferenceError;
}

impl IntoPortError for LlamaCppError {
    fn into_port_error(self) -> InferenceError {
        failure("could not start llama.cpp", self)
    }
}

impl IntoPortError for LlamaModelLoadError {
    fn into_port_error(self) -> InferenceError {
        match self {
            // llama-cpp-2 only takes paths that are valid UTF-8 without NUL
            // bytes: for this engine, any other file cannot be read.
            Self::PathToStrError(_) | Self::NullError(_) => InferenceError::ModelNotFound,
            // The file was checked to exist and to start like a GGUF file
            // before loading, so llama.cpp failed on its content or memory.
            Self::NullResult => failure(
                "llama.cpp could not load the model (unknown architecture, \
                 damaged file or not enough memory)",
                self,
            ),
        }
    }
}

impl IntoPortError for ChatTemplateError {
    fn into_port_error(self) -> InferenceError {
        match self {
            Self::MissingTemplate => InferenceError::MissingChatTemplate,
            // A template that is not readable text cannot be applied.
            Self::NullError(_) | Self::Utf8Error(_) => InferenceError::UnsupportedChatTemplate,
        }
    }
}

impl IntoPortError for ApplyChatTemplateError {
    fn into_port_error(self) -> InferenceError {
        match self {
            // llama.cpp returns a negative code when the template is not one
            // its built-in template engine recognises.
            Self::FfiError(_) => InferenceError::UnsupportedChatTemplate,
            Self::NulError(_) | Self::FromUtf8Error(_) | Self::NullResult => {
                failure("llama.cpp could not apply the chat template", self)
            }
        }
    }
}

impl IntoPortError for NewLlamaChatMessageError {
    fn into_port_error(self) -> InferenceError {
        failure("a message cannot be handed to llama.cpp", self)
    }
}

impl IntoPortError for LlamaContextLoadError {
    fn into_port_error(self) -> InferenceError {
        failure(
            "llama.cpp could not create a context (not enough memory?)",
            self,
        )
    }
}

impl IntoPortError for DecodeError {
    fn into_port_error(self) -> InferenceError {
        match self {
            // No free slot left in the context window: the text no longer fits.
            Self::NoKvCacheSlot => InferenceError::ContextTooLong,
            Self::NTokensZero | Self::Unknown(_) => {
                failure("llama.cpp could not evaluate the tokens", self)
            }
        }
    }
}

impl IntoPortError for BatchAddError {
    fn into_port_error(self) -> InferenceError {
        failure("llama.cpp could not queue a token", self)
    }
}

/// A generic engine failure that says what was being done and keeps the
/// library's own message, for the logs.
fn failure(what: &str, error: impl std::fmt::Display) -> InferenceError {
    InferenceError::EngineFailure(format!("{what}: {error}"))
}

#[cfg(test)]
mod tests {
    use std::ffi::{CString, NulError};
    use std::path::PathBuf;

    use super::*;

    /// The error a text with a NUL character gives when it is turned into
    /// a C string, as llama-cpp-2 does before calling llama.cpp.
    fn nul_error() -> NulError {
        CString::new("a\0b").unwrap_err()
    }

    /// Checks the error is a generic engine failure that keeps the
    /// library's message for the logs.
    fn assert_engine_failure_mentioning(error: InferenceError, library_message: &str) {
        match error {
            InferenceError::EngineFailure(text) => assert!(
                text.contains(library_message),
                "{text:?} does not mention {library_message:?}"
            ),
            other => panic!("expected an engine failure, got {other:?}"),
        }
    }

    #[test]
    fn a_second_backend_initialisation_is_an_engine_failure() {
        assert_engine_failure_mentioning(
            LlamaCppError::BackendAlreadyInitialized.into_port_error(),
            "BackendAlreadyInitialized",
        );
    }

    #[test]
    fn a_path_llama_cpp_cannot_take_is_a_model_it_cannot_read() {
        let error = LlamaModelLoadError::PathToStrError(PathBuf::from("/models/x.gguf"));

        assert_eq!(error.into_port_error(), InferenceError::ModelNotFound);
    }

    #[test]
    fn a_path_with_a_nul_character_is_a_model_it_cannot_read() {
        assert_eq!(
            LlamaModelLoadError::NullError(nul_error()).into_port_error(),
            InferenceError::ModelNotFound
        );
    }

    #[test]
    fn a_model_llama_cpp_fails_to_load_is_an_engine_failure() {
        assert_engine_failure_mentioning(
            LlamaModelLoadError::NullResult.into_port_error(),
            "null result",
        );
    }

    #[test]
    fn a_model_without_a_chat_template_is_reported_as_such() {
        assert_eq!(
            ChatTemplateError::MissingTemplate.into_port_error(),
            InferenceError::MissingChatTemplate
        );
    }

    #[test]
    fn a_chat_template_that_is_not_valid_text_is_unsupported() {
        let not_utf8 = String::from_utf8(vec![0xFF]).unwrap_err().utf8_error();

        assert_eq!(
            ChatTemplateError::Utf8Error(not_utf8).into_port_error(),
            InferenceError::UnsupportedChatTemplate
        );
    }

    #[test]
    fn a_chat_template_with_a_nul_character_is_unsupported() {
        assert_eq!(
            ChatTemplateError::NullError(nul_error()).into_port_error(),
            InferenceError::UnsupportedChatTemplate
        );
    }

    #[test]
    fn a_chat_template_llama_cpp_does_not_recognise_is_unsupported() {
        assert_eq!(
            ApplyChatTemplateError::FfiError(-1).into_port_error(),
            InferenceError::UnsupportedChatTemplate
        );
    }

    #[test]
    fn a_template_applied_to_no_text_is_an_engine_failure() {
        assert_engine_failure_mentioning(
            ApplyChatTemplateError::NullResult.into_port_error(),
            "null result",
        );
    }

    #[test]
    fn a_template_that_cannot_take_a_text_or_give_one_back_is_an_engine_failure() {
        let not_utf8 = String::from_utf8(vec![0xFF]).unwrap_err();

        assert_engine_failure_mentioning(
            ApplyChatTemplateError::NulError(nul_error()).into_port_error(),
            "nul byte",
        );
        assert_engine_failure_mentioning(
            ApplyChatTemplateError::FromUtf8Error(not_utf8).into_port_error(),
            "invalid utf-8",
        );
    }

    #[test]
    fn a_message_with_a_nul_character_is_an_engine_failure() {
        assert_engine_failure_mentioning(
            NewLlamaChatMessageError::NulError(nul_error()).into_port_error(),
            "nul byte",
        );
    }

    #[test]
    fn a_context_llama_cpp_cannot_create_is_an_engine_failure() {
        assert_engine_failure_mentioning(
            LlamaContextLoadError::NullReturn.into_port_error(),
            "null reference",
        );
    }

    #[test]
    fn a_full_context_window_while_decoding_means_the_context_is_too_long() {
        assert_eq!(
            DecodeError::NoKvCacheSlot.into_port_error(),
            InferenceError::ContextTooLong
        );
    }

    #[test]
    fn any_other_decoding_error_is_an_engine_failure() {
        assert_engine_failure_mentioning(
            DecodeError::Unknown(-3).into_port_error(),
            "Decode Error -3",
        );
        assert_engine_failure_mentioning(
            DecodeError::NTokensZero.into_port_error(),
            "n_tokens == 0",
        );
    }

    #[test]
    fn a_batch_without_room_is_an_engine_failure() {
        assert_engine_failure_mentioning(
            BatchAddError::InsufficientSpace(8).into_port_error(),
            "Insufficient Space",
        );
    }
}
