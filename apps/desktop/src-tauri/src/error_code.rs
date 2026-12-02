use libria_application::ApplicationError;
use libria_application::ports::{InferenceError, LibraryError, RepositoryError};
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
    /// The conversation already waits for a reply, or a model is already
    /// loading.
    Busy,
    /// The model cannot change while a reply is queued or being written.
    ModelInUse,
    /// No conversation has the id the command named: it was deleted, or
    /// never existed.
    ConversationNotFound,
    /// The conversations could not be read or saved (disk full, damaged
    /// file); details go to the logs.
    StorageFailure,
    /// No model of the library has the path the command named: the page
    /// asked to load a file it had not imported.
    ModelNotInLibrary,
    /// The library of models could not be read or saved, or a model's file
    /// could not be deleted; details go to the logs.
    LibraryFailure,
    /// A conversation title was empty or only whitespace.
    EmptyTitle,
    /// A conversation title was longer than the limit.
    TitleTooLong,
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
            ApplicationError::ReplyPending | ApplicationError::ModelLoading => Self::Busy,
            ApplicationError::ModelInUse => Self::ModelInUse,
            ApplicationError::Library(error) => error.into(),
            // No command runs the model catalogue's use cases yet, so these
            // cannot reach the window. They get codes of their own, and
            // translations, along with the commands that can meet them.
            ApplicationError::Catalog(_)
            | ApplicationError::Download(_)
            | ApplicationError::NotEnoughDiskSpace { .. }
            | ApplicationError::ChecksumMismatch => Self::Internal,
        }
    }
}

impl From<DomainError> for ErrorCode {
    fn from(error: DomainError) -> Self {
        match error {
            DomainError::EmptyText => Self::EmptyMessage,
            // The use cases never save a conversation in the middle of a
            // reply; meeting one means it is busy.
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
            DomainError::EmptyTitle => Self::EmptyTitle,
            DomainError::TitleTooLong => Self::TitleTooLong,
            // Only a store rebuilding a conversation meets these, and it
            // reports them as a storage failure.
            DomainError::InterruptedNonAssistantMessage | DomainError::MisplacedSystemMessage => {
                Self::Internal
            }
            // Only the model catalogue meets these, and no command runs it
            // yet (see `ApplicationError::Catalog` above).
            DomainError::InvalidRepositoryId
            | DomainError::EmptyFileName
            | DomainError::InvalidChecksum
            | DomainError::ProgressBeyondTotal => Self::Internal,
        }
    }
}

impl From<RepositoryError> for ErrorCode {
    fn from(error: RepositoryError) -> Self {
        match error {
            RepositoryError::NotFound => Self::ConversationNotFound,
            // The worker logs the details before they are dropped here.
            RepositoryError::StorageFailure(_) => Self::StorageFailure,
        }
    }
}

impl From<LibraryError> for ErrorCode {
    fn from(error: LibraryError) -> Self {
        match error {
            LibraryError::NotInLibrary => Self::ModelNotInLibrary,
            // The same codes as the engine's: the user meets the same
            // problem, a file to import or to load that is gone or no GGUF.
            LibraryError::FileNotFound => Self::ModelNotFound,
            LibraryError::UnsupportedFormat => Self::UnsupportedFormat,
            // The worker logs the details before they are dropped here.
            LibraryError::Storage(_) => Self::LibraryFailure,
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
    use libria_application::ports::{CatalogError, DownloadError, LibraryError};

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
            (ApplicationError::ReplyPending, ErrorCode::Busy),
            (ApplicationError::ModelLoading, ErrorCode::Busy),
            (ApplicationError::ModelInUse, ErrorCode::ModelInUse),
            (DomainError::EmptyTitle.into(), ErrorCode::EmptyTitle),
            (DomainError::TitleTooLong.into(), ErrorCode::TitleTooLong),
            (
                RepositoryError::NotFound.into(),
                ErrorCode::ConversationNotFound,
            ),
            (
                RepositoryError::StorageFailure("disk full".to_owned()).into(),
                ErrorCode::StorageFailure,
            ),
            (DomainError::InvalidRepositoryId.into(), ErrorCode::Internal),
            (DomainError::EmptyFileName.into(), ErrorCode::Internal),
            (DomainError::InvalidChecksum.into(), ErrorCode::Internal),
            (DomainError::ProgressBeyondTotal.into(), ErrorCode::Internal),
            (CatalogError::RepositoryNotFound.into(), ErrorCode::Internal),
            (DownloadError::AccessDenied.into(), ErrorCode::Internal),
            (
                LibraryError::NotInLibrary.into(),
                ErrorCode::ModelNotInLibrary,
            ),
            (LibraryError::FileNotFound.into(), ErrorCode::ModelNotFound),
            (
                LibraryError::UnsupportedFormat.into(),
                ErrorCode::UnsupportedFormat,
            ),
            (
                LibraryError::Storage("disk full".to_owned()).into(),
                ErrorCode::LibraryFailure,
            ),
            (
                ApplicationError::NotEnoughDiskSpace {
                    needed_bytes: 2,
                    available_bytes: 1,
                },
                ErrorCode::Internal,
            ),
            (ApplicationError::ChecksumMismatch, ErrorCode::Internal),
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
            (ErrorCode::ModelInUse, "model_in_use"),
            (ErrorCode::ConversationNotFound, "conversation_not_found"),
            (ErrorCode::StorageFailure, "storage_failure"),
            (ErrorCode::ModelNotInLibrary, "model_not_in_library"),
            (ErrorCode::LibraryFailure, "library_failure"),
            (ErrorCode::EmptyTitle, "empty_title"),
            (ErrorCode::TitleTooLong, "title_too_long"),
            (ErrorCode::EngineFailure, "engine_failure"),
            (ErrorCode::EngineStopped, "engine_stopped"),
            (ErrorCode::Internal, "internal"),
        ];

        for (code, name) in cases {
            assert_eq!(serde_json::to_value(code).unwrap(), name);
        }
    }

    /// Every code, in declaration order.
    const EVERY_CODE: [ErrorCode; 20] = [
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
        ErrorCode::ModelInUse,
        ErrorCode::ConversationNotFound,
        ErrorCode::StorageFailure,
        ErrorCode::ModelNotInLibrary,
        ErrorCode::LibraryFailure,
        ErrorCode::EmptyTitle,
        ErrorCode::TitleTooLong,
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
            | ErrorCode::ModelInUse
            | ErrorCode::ConversationNotFound
            | ErrorCode::StorageFailure
            | ErrorCode::ModelNotInLibrary
            | ErrorCode::LibraryFailure
            | ErrorCode::EmptyTitle
            | ErrorCode::TitleTooLong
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
