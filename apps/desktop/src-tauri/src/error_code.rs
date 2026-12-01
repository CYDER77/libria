use libria_application::ApplicationError;
use libria_application::ports::{InferenceError, RepositoryError};
use libria_domain::DomainError;
use serde::Serialize;

/// Why a command failed, as a stable code the frontend translates into the
/// user's language. Only the code crosses to the frontend, never an error
/// text, so the UI shows translated messages and nothing leaks from the
/// libraries underneath.
///
/// Each variant is sent as its snake_case name (`NoModelLoaded` becomes
/// `"no_model_loaded"`). These names are a contract with the frontend's
/// `ErrorCode` type: renaming one breaks the UI.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorCode {
    /// The message was empty or only whitespace.
    EmptyMessage,
    /// The model path was empty, or names no file.
    InvalidModelPath,
    /// The model file does not exist or cannot be read.
    ModelNotFound,
    /// The file is not in a format the engine can load.
    UnsupportedFormat,
    /// A reply was asked for before any model was loaded.
    NoModelLoaded,
    /// The conversation no longer fits in the model's context window.
    ContextTooLong,
    /// The model file has no chat template (usually a base model rather
    /// than a chat model).
    MissingChatTemplate,
    /// The model's chat template is one the engine cannot apply.
    UnsupportedChatTemplate,
    /// The model finished its reply without writing any text.
    EmptyReply,
    /// The engine is already loading a model or writing a reply.
    Busy,
    /// The engine failed in an unexpected way; details go to the logs.
    EngineFailure,
    /// The engine's thread has stopped, so nothing works until the app
    /// restarts.
    EngineStopped,
    /// A failure that the commands should never cause: a bug.
    Internal,
}

// The matches below list every variant, with no `_` catch-all: when a new
// error appears, the compiler points here so it gets a code on purpose.
impl From<ApplicationError> for ErrorCode {
    fn from(error: ApplicationError) -> Self {
        match error {
            ApplicationError::Domain(error) => error.into(),
            ApplicationError::Inference(error) => error.into(),
            ApplicationError::Repository(error) => error.into(),
            ApplicationError::EmptyReply => Self::EmptyReply,
        }
    }
}

impl From<DomainError> for ErrorCode {
    fn from(error: DomainError) -> Self {
        match error {
            DomainError::EmptyText => Self::EmptyMessage,
            // The worker runs one reply at a time, so this only means busy.
            DomainError::ReplyInProgress => Self::Busy,
            // The display name comes from the file name, so a blank one
            // means the path names no file.
            DomainError::EmptyModelName | DomainError::EmptyModelPath => Self::InvalidModelPath,
            // The commands never end a reply themselves and always use the
            // default generation settings, which are valid.
            DomainError::NoReplyInProgress
            | DomainError::InvalidTemperature
            | DomainError::InvalidTopP
            | DomainError::InvalidMaxTokens
            | DomainError::ReservedSeed => Self::Internal,
            // No command renames a conversation yet. They get codes of
            // their own when one does.
            DomainError::EmptyTitle | DomainError::TitleTooLong => Self::Internal,
            // Only a store rebuilding a conversation meets these, and it
            // reports them as a storage failure.
            DomainError::InterruptedNonAssistantMessage | DomainError::MisplacedSystemMessage => {
                Self::Internal
            }
        }
    }
}

impl From<RepositoryError> for ErrorCode {
    fn from(error: RepositoryError) -> Self {
        match error {
            // The worker only reaches the conversation it created, so it
            // is always there. A storage failure (disk full, damaged file)
            // has no code of its own yet; the worker logs its details.
            // Both get codes of their own once the user can pick a
            // conversation.
            RepositoryError::NotFound | RepositoryError::StorageFailure(_) => Self::Internal,
        }
    }
}

impl From<InferenceError> for ErrorCode {
    fn from(error: InferenceError) -> Self {
        match error {
            InferenceError::ModelNotFound => Self::ModelNotFound,
            InferenceError::UnsupportedFormat => Self::UnsupportedFormat,
            InferenceError::NoModelLoaded => Self::NoModelLoaded,
            InferenceError::ContextTooLong => Self::ContextTooLong,
            InferenceError::MissingChatTemplate => Self::MissingChatTemplate,
            InferenceError::UnsupportedChatTemplate => Self::UnsupportedChatTemplate,
            InferenceError::EngineFailure(_) => Self::EngineFailure,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_application_error_has_its_code() {
        let cases = [
            (DomainError::EmptyText.into(), ErrorCode::EmptyMessage),
            (DomainError::ReplyInProgress.into(), ErrorCode::Busy),
            (
                DomainError::EmptyModelName.into(),
                ErrorCode::InvalidModelPath,
            ),
            (
                DomainError::EmptyModelPath.into(),
                ErrorCode::InvalidModelPath,
            ),
            (DomainError::NoReplyInProgress.into(), ErrorCode::Internal),
            (DomainError::InvalidTemperature.into(), ErrorCode::Internal),
            (DomainError::InvalidTopP.into(), ErrorCode::Internal),
            (DomainError::InvalidMaxTokens.into(), ErrorCode::Internal),
            (DomainError::ReservedSeed.into(), ErrorCode::Internal),
            (
                DomainError::InterruptedNonAssistantMessage.into(),
                ErrorCode::Internal,
            ),
            (
                DomainError::MisplacedSystemMessage.into(),
                ErrorCode::Internal,
            ),
            (
                InferenceError::ModelNotFound.into(),
                ErrorCode::ModelNotFound,
            ),
            (
                InferenceError::UnsupportedFormat.into(),
                ErrorCode::UnsupportedFormat,
            ),
            (
                InferenceError::NoModelLoaded.into(),
                ErrorCode::NoModelLoaded,
            ),
            (
                InferenceError::ContextTooLong.into(),
                ErrorCode::ContextTooLong,
            ),
            (
                InferenceError::MissingChatTemplate.into(),
                ErrorCode::MissingChatTemplate,
            ),
            (
                InferenceError::UnsupportedChatTemplate.into(),
                ErrorCode::UnsupportedChatTemplate,
            ),
            (
                InferenceError::EngineFailure("out of memory".to_owned()).into(),
                ErrorCode::EngineFailure,
            ),
            (ApplicationError::EmptyReply, ErrorCode::EmptyReply),
            // No command renames a conversation or opens one by id yet,
            // and storage failures have no code of their own yet.
            (DomainError::EmptyTitle.into(), ErrorCode::Internal),
            (DomainError::TitleTooLong.into(), ErrorCode::Internal),
            (RepositoryError::NotFound.into(), ErrorCode::Internal),
            (
                RepositoryError::StorageFailure("disk full".to_owned()).into(),
                ErrorCode::Internal,
            ),
        ];

        for (error, code) in cases {
            assert_eq!(ErrorCode::from(error.clone()), code, "for {error:?}");
        }
    }

    #[test]
    fn codes_cross_to_the_frontend_as_their_snake_case_names() {
        let cases = [
            (ErrorCode::EmptyMessage, "empty_message"),
            (ErrorCode::InvalidModelPath, "invalid_model_path"),
            (ErrorCode::ModelNotFound, "model_not_found"),
            (ErrorCode::UnsupportedFormat, "unsupported_format"),
            (ErrorCode::NoModelLoaded, "no_model_loaded"),
            (ErrorCode::ContextTooLong, "context_too_long"),
            (ErrorCode::MissingChatTemplate, "missing_chat_template"),
            (
                ErrorCode::UnsupportedChatTemplate,
                "unsupported_chat_template",
            ),
            (ErrorCode::EmptyReply, "empty_reply"),
            (ErrorCode::Busy, "busy"),
            (ErrorCode::EngineFailure, "engine_failure"),
            (ErrorCode::EngineStopped, "engine_stopped"),
            (ErrorCode::Internal, "internal"),
        ];

        for (code, name) in cases {
            assert_eq!(serde_json::to_value(code).unwrap(), name);
        }
    }

    /// Every code, in declaration order.
    const EVERY_CODE: [ErrorCode; 13] = [
        ErrorCode::EmptyMessage,
        ErrorCode::InvalidModelPath,
        ErrorCode::ModelNotFound,
        ErrorCode::UnsupportedFormat,
        ErrorCode::NoModelLoaded,
        ErrorCode::ContextTooLong,
        ErrorCode::MissingChatTemplate,
        ErrorCode::UnsupportedChatTemplate,
        ErrorCode::EmptyReply,
        ErrorCode::Busy,
        ErrorCode::EngineFailure,
        ErrorCode::EngineStopped,
        ErrorCode::Internal,
    ];

    /// Does nothing when run. Its `match` has no `_` arm, so a new variant
    /// stops the build here: add it to `EVERY_CODE` above, and to
    /// `ERROR_CODES` in src/lib/api.ts, which the test below compares.
    fn reminder_to_list(code: ErrorCode) {
        match code {
            ErrorCode::EmptyMessage
            | ErrorCode::InvalidModelPath
            | ErrorCode::ModelNotFound
            | ErrorCode::UnsupportedFormat
            | ErrorCode::NoModelLoaded
            | ErrorCode::ContextTooLong
            | ErrorCode::MissingChatTemplate
            | ErrorCode::UnsupportedChatTemplate
            | ErrorCode::EmptyReply
            | ErrorCode::Busy
            | ErrorCode::EngineFailure
            | ErrorCode::EngineStopped
            | ErrorCode::Internal => {}
        }
    }

    /// The codes listed in `ERROR_CODES`, the frontend's copy of this enum.
    fn frontend_codes() -> Vec<String> {
        // Read at compile time, so this test is rebuilt when api.ts changes.
        let api = include_str!("../../src/lib/api.ts");
        let start = api
            .find("ERROR_CODES = [")
            .expect("api.ts declares ERROR_CODES");
        let list = &api[start..];
        let end = list.find(']').expect("ERROR_CODES has an end");
        // The codes are the quoted strings: every second piece between quotes.
        list[..end]
            .split('\'')
            .skip(1)
            .step_by(2)
            .map(str::to_owned)
            .collect()
    }

    #[test]
    fn the_frontend_lists_every_code_and_no_other() {
        let mut backend: Vec<String> = EVERY_CODE
            .into_iter()
            .map(|code| {
                reminder_to_list(code);
                serde_json::to_value(code)
                    .unwrap()
                    .as_str()
                    .unwrap()
                    .to_owned()
            })
            .collect();
        let mut frontend = frontend_codes();
        backend.sort();
        frontend.sort();

        assert_eq!(
            frontend, backend,
            "ERROR_CODES in src/lib/api.ts must list exactly the ErrorCode variants"
        );
    }
}
