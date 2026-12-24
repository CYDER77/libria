use libria_application::ApplicationError;
use libria_application::ports::{
    CatalogError, DownloadError, DownloadListError, InferenceError, LibraryError, RepositoryError,
    SecretStoreError,
};
use libria_domain::{AccessRefusal, DomainError, Reason};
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
    /// The file holds only part of a model, such as a multi-token
    /// prediction head, and cannot chat on its own.
    IncompleteModel,
    /// The model's file is damaged or was cut short.
    DamagedFile,
    /// The file goes with a model, such as a vision projector, and is none
    /// itself.
    CompanionFile,
    /// The model is of a kind that does not chat, such as one that turns
    /// texts into numbers; its architecture goes to the logs.
    NotChatModel,
    /// The model's folder lacks one of its files; its name goes to the
    /// logs.
    MissingModelFile,
    /// The model belongs to a family of networks the engine cannot run;
    /// its name goes to the logs.
    UnsupportedArchitecture,
    /// The model's weights are compressed, or hold numbers of a type, that
    /// the engine cannot read.
    UnsupportedQuantization,
    /// The computer has too little memory to spare for the model.
    NotEnoughMemory,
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
    /// The model to remove is the one loaded now: another one must be
    /// loaded first.
    ModelLoaded,
    /// The model catalogue could not be reached: no network, most likely.
    Offline,
    /// The model catalogue was reached but did not answer in time.
    TimedOut,
    /// The model catalogue refuses requests for a while, because too many
    /// were made.
    RateLimited,
    /// No repository of the catalogue has this id, or it is private.
    RepositoryNotFound,
    /// The catalogue has no such file any more, or it is private.
    RemoteFileNotFound,
    /// The repository is gated, its publisher asking users to accept terms,
    /// and the user gave no token of an account that did.
    TokenMissing,
    /// The catalogue does not accept the user's token, or the token may not
    /// read gated repositories.
    TokenRefused,
    /// The repository is gated, and the user's account did not accept its
    /// terms, or was not approved yet.
    TermsNotAccepted,
    /// The text given as a token cannot be one.
    InvalidToken,
    /// The system has no keychain to keep the token in; details go to the
    /// logs.
    KeychainUnavailable,
    /// The system's keychain stayed locked.
    KeychainLocked,
    /// The system's keychain failed; details go to the logs.
    KeychainFailure,
    /// The catalogue failed, or gave an answer that could not be read;
    /// details go to the logs.
    CatalogueUnavailable,
    /// The connection dropped during a download; what arrived is kept.
    NetworkFailure,
    /// A downloaded file could not be written, read back or deleted on
    /// disk; details go to the logs.
    DownloadStorageFailure,
    /// The disk has too little free space for the rest of the file.
    NotEnoughDiskSpace,
    /// The downloaded file was damaged on the way, so it was deleted.
    ChecksumMismatch,
    /// A failure that the commands should never cause: a bug.
    Internal,
}

/// The code of a failed use case. A failure of the engine, of a storage,
/// of the catalogue or of the network carries details that the code
/// drops, so they are written to the log first.
pub(crate) fn code_of(error: ApplicationError) -> ErrorCode {
    match &error {
        ApplicationError::Inference(InferenceError::EngineFailure(details)) => {
            tracing::error!("inference engine failure: {details}");
        }
        ApplicationError::Inference(InferenceError::EngineCrashed(details)) => {
            tracing::error!("inference engine crashed: {details}");
        }
        ApplicationError::Inference(InferenceError::EngineTimedOut(details)) => {
            tracing::error!("inference engine did not answer in time: {details}");
        }
        // `Debug` writes the names a file gives with their control characters
        // escaped.
        ApplicationError::Inference(InferenceError::Unusable { reason, details }) => {
            let details = details.as_deref().unwrap_or("refused before it was loaded");
            tracing::warn!("the model cannot be run, {reason:?}: {details}");
        }
        ApplicationError::Library(LibraryError::Unusable(reason)) => {
            tracing::warn!("the model cannot be run, {reason:?}: not imported");
        }
        ApplicationError::Unusable(reason) => {
            tracing::warn!("the model cannot be run, {reason:?}: not downloaded");
        }
        ApplicationError::Repository(RepositoryError::StorageFailure(details)) => {
            tracing::error!("conversation storage failure: {details}");
        }
        ApplicationError::Library(LibraryError::Storage(details)) => {
            tracing::error!("model library failure: {details}");
        }
        ApplicationError::Catalog(CatalogError::Unavailable(details)) => {
            tracing::warn!("model catalogue unavailable: {details}");
        }
        ApplicationError::Download(DownloadError::Network(details)) => {
            tracing::warn!("model download cut: {details}");
        }
        ApplicationError::Download(DownloadError::Storage(details)) => {
            tracing::error!("model download could not be written: {details}");
        }
        ApplicationError::DownloadList(DownloadListError::Storage(details)) => {
            tracing::error!("list of downloads failure: {details}");
        }
        ApplicationError::SecretStore(SecretStoreError::Unavailable(details)) => {
            tracing::warn!("no keychain to keep the token in: {details}");
        }
        ApplicationError::SecretStore(SecretStoreError::Failure(details)) => {
            tracing::error!("keychain failure: {details}");
        }
        _ => {}
    }
    error.into()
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
            ApplicationError::ModelLoaded => Self::ModelLoaded,
            ApplicationError::Catalog(error) => error.into(),
            ApplicationError::Download(error) => error.into(),
            ApplicationError::Unusable(reason) => reason.into(),
            ApplicationError::NotEnoughDiskSpace { .. } => Self::NotEnoughDiskSpace,
            ApplicationError::ChecksumMismatch => Self::ChecksumMismatch,
            ApplicationError::SecretStore(error) => error.into(),
            ApplicationError::TokenRefused => Self::TokenRefused,
            // A bug in the downloader, which the transfer thread logs.
            ApplicationError::TransferStopped => Self::Internal,
            // Kept in the same database file as the library, beside it.
            ApplicationError::DownloadList(DownloadListError::Storage(_)) => Self::LibraryFailure,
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
            // default generation settings, which are valid; and the page
            // offers to go on only with a reply that can, and to try again
            // only without an answer.
            DomainError::NoReplyInProgress
            | DomainError::NoReplyToContinue
            | DomainError::NoReplyToRetry
            | DomainError::InvalidTemperature
            | DomainError::InvalidTopP
            | DomainError::InvalidMaxTokens
            | DomainError::ReservedSeed => Self::Internal,
            DomainError::EmptyTitle => Self::EmptyTitle,
            DomainError::TitleTooLong => Self::TitleTooLong,
            // Only a store rebuilding a conversation meets these, and it
            // reports them as a storage failure.
            DomainError::InterruptedNonAssistantMessage
            | DomainError::ReasoningInNonAssistantMessage
            | DomainError::MisplacedSystemMessage => Self::Internal,
            // Met when the page names a repository or a file: text that is
            // no repository id, or no file name, names nothing there.
            DomainError::InvalidRepositoryId => Self::RepositoryNotFound,
            DomainError::EmptyFileName => Self::RemoteFileNotFound,
            DomainError::InvalidToken => Self::InvalidToken,
            // The page sends back the files and checksums the catalogue
            // gave it, and the downloader checks the progress it reports:
            // only a bug breaks these.
            DomainError::InvalidChecksum
            | DomainError::InvalidPackage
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
            LibraryError::Unusable(reason) => reason.into(),
            // The worker logs the details before they are dropped here.
            LibraryError::Storage(_) => Self::LibraryFailure,
        }
    }
}

/// One code per kind of reason, wherever a model is refused: before it is
/// downloaded, as it is imported or as it is loaded, the user meets the
/// same problem.
impl From<Reason> for ErrorCode {
    fn from(reason: Reason) -> Self {
        match reason {
            Reason::CompanionFile => Self::CompanionFile,
            Reason::MissingFiles(None) => Self::IncompleteModel,
            Reason::MissingFiles(Some(_)) => Self::MissingModelFile,
            Reason::DamagedFile => Self::DamagedFile,
            Reason::NotChatModel(_) => Self::NotChatModel,
            Reason::UnknownArchitecture(_) => Self::UnsupportedArchitecture,
            Reason::UnsupportedQuantization(_) | Reason::UnknownTensorType(_) => {
                Self::UnsupportedQuantization
            }
            Reason::NoChatTemplate => Self::MissingChatTemplate,
            Reason::UnsupportedChatTemplate => Self::UnsupportedChatTemplate,
            Reason::AccessRefused(refusal) => refusal.into(),
            Reason::TooLarge(_) => Self::NotEnoughMemory,
        }
    }
}

/// The same code whether the catalogue refused a listing or a download.
impl From<AccessRefusal> for ErrorCode {
    fn from(refusal: AccessRefusal) -> Self {
        match refusal {
            AccessRefusal::NoToken => Self::TokenMissing,
            AccessRefusal::TokenRefused => Self::TokenRefused,
            AccessRefusal::TermsNotAccepted => Self::TermsNotAccepted,
        }
    }
}

impl From<SecretStoreError> for ErrorCode {
    fn from(error: SecretStoreError) -> Self {
        match error {
            // The caller logs the details before they are dropped here.
            SecretStoreError::Unavailable(_) => Self::KeychainUnavailable,
            SecretStoreError::Locked => Self::KeychainLocked,
            SecretStoreError::Failure(_) => Self::KeychainFailure,
        }
    }
}

impl From<CatalogError> for ErrorCode {
    fn from(error: CatalogError) -> Self {
        match error {
            CatalogError::RepositoryNotFound => Self::RepositoryNotFound,
            CatalogError::AccessRefused(refusal) => refusal.into(),
            CatalogError::Offline => Self::Offline,
            CatalogError::TimedOut => Self::TimedOut,
            CatalogError::RateLimited { .. } => Self::RateLimited,
            // The caller logs the details before they are dropped here.
            CatalogError::Unavailable(_) => Self::CatalogueUnavailable,
        }
    }
}

impl From<DownloadError> for ErrorCode {
    fn from(error: DownloadError) -> Self {
        match error {
            DownloadError::AccessRefused(refusal) => refusal.into(),
            DownloadError::NotFound => Self::RemoteFileNotFound,
            DownloadError::Offline => Self::Offline,
            DownloadError::TimedOut => Self::TimedOut,
            DownloadError::RateLimited { .. } => Self::RateLimited,
            // The caller logs the details before they are dropped here.
            DownloadError::Network(_) => Self::NetworkFailure,
            DownloadError::Storage(_) => Self::DownloadStorageFailure,
        }
    }
}

impl From<InferenceError> for ErrorCode {
    fn from(error: InferenceError) -> Self {
        match error {
            InferenceError::ModelNotFound => Self::ModelNotFound,
            InferenceError::UnsupportedFormat => Self::UnsupportedFormat,
            InferenceError::Unusable { reason, .. } => reason.into(),
            InferenceError::NoModelLoaded => Self::NoModelLoaded,
            InferenceError::ContextTooLong => Self::ContextTooLong,
            // To the user, an engine that crashed or went silent has failed.
            InferenceError::EngineCrashed(_)
            | InferenceError::EngineTimedOut(_)
            | InferenceError::EngineFailure(_) => Self::EngineFailure,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use libria_domain::MemoryShortage;

    use super::*;
    use crate::logging::capture::log_of;

    #[test]
    fn the_details_a_code_drops_are_logged_first() {
        let cases: [(ApplicationError, ErrorCode, &str); 19] = [
            (
                SecretStoreError::Unavailable("no session bus".to_owned()).into(),
                ErrorCode::KeychainUnavailable,
                "no session bus",
            ),
            (
                SecretStoreError::Failure("the bus hung up".to_owned()).into(),
                ErrorCode::KeychainFailure,
                "the bus hung up",
            ),
            (
                InferenceError::EngineFailure("out of memory".to_owned()).into(),
                ErrorCode::EngineFailure,
                "out of memory",
            ),
            (
                InferenceError::EngineCrashed("signal: 11".to_owned()).into(),
                ErrorCode::EngineFailure,
                "signal: 11",
            ),
            (
                InferenceError::EngineTimedOut("silent for 60 s".to_owned()).into(),
                ErrorCode::EngineFailure,
                "silent for 60 s",
            ),
            (
                InferenceError::from(Reason::MissingFiles(Some("tokenizer.json".to_owned())))
                    .into(),
                ErrorCode::MissingModelFile,
                "tokenizer.json",
            ),
            (
                InferenceError::from(Reason::UnknownArchitecture("mamba".to_owned())).into(),
                ErrorCode::UnsupportedArchitecture,
                "mamba",
            ),
            (
                InferenceError::from(Reason::NotChatModel("eagle3".to_owned())).into(),
                ErrorCode::NotChatModel,
                "eagle3",
            ),
            (
                LibraryError::Unusable(Reason::UnknownArchitecture("mamba".to_owned())).into(),
                ErrorCode::UnsupportedArchitecture,
                "mamba",
            ),
            (
                LibraryError::Unusable(Reason::NotChatModel("eagle3".to_owned())).into(),
                ErrorCode::NotChatModel,
                "eagle3",
            ),
            (
                ApplicationError::Unusable(Reason::UnknownTensorType("145".to_owned())),
                ErrorCode::UnsupportedQuantization,
                "145",
            ),
            (
                InferenceError::from(Reason::TooLarge(Some(MemoryShortage {
                    needed_bytes: 16_000_000_000,
                    available_bytes: 9_000_000_000,
                })))
                .into(),
                ErrorCode::NotEnoughMemory,
                "16000000000",
            ),
            (
                InferenceError::Unusable {
                    reason: Reason::DamagedFile,
                    details: Some("data is not within the file bounds".to_owned()),
                }
                .into(),
                ErrorCode::DamagedFile,
                "data is not within the file bounds",
            ),
            (
                RepositoryError::StorageFailure("disk full".to_owned()).into(),
                ErrorCode::StorageFailure,
                "disk full",
            ),
            (
                LibraryError::Storage("database is locked".to_owned()).into(),
                ErrorCode::LibraryFailure,
                "database is locked",
            ),
            (
                CatalogError::Unavailable("502 Bad Gateway".to_owned()).into(),
                ErrorCode::CatalogueUnavailable,
                "502 Bad Gateway",
            ),
            (
                DownloadError::Network("connection reset".to_owned()).into(),
                ErrorCode::NetworkFailure,
                "connection reset",
            ),
            (
                DownloadError::Storage("read-only file system".to_owned()).into(),
                ErrorCode::DownloadStorageFailure,
                "read-only file system",
            ),
            (
                DownloadListError::Storage("no such table: downloads".to_owned()).into(),
                ErrorCode::LibraryFailure,
                "no such table: downloads",
            ),
        ];

        for (error, expected, details) in cases {
            let mut code = None;
            let log = log_of(|| code = Some(code_of(error)));

            assert_eq!(code, Some(expected));
            assert!(log.contains(details), "log: {log:?}");
        }
    }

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
                InferenceError::EngineFailure("out of memory".to_owned()).into(),
                ErrorCode::EngineFailure,
            ),
            (
                InferenceError::EngineCrashed("signal: 11".to_owned()).into(),
                ErrorCode::EngineFailure,
            ),
            (
                InferenceError::EngineTimedOut("silent for 60 s".to_owned()).into(),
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
            (
                DomainError::InvalidRepositoryId.into(),
                ErrorCode::RepositoryNotFound,
            ),
            (
                DomainError::EmptyFileName.into(),
                ErrorCode::RemoteFileNotFound,
            ),
            (DomainError::InvalidChecksum.into(), ErrorCode::Internal),
            (DomainError::ProgressBeyondTotal.into(), ErrorCode::Internal),
            (
                CatalogError::RepositoryNotFound.into(),
                ErrorCode::RepositoryNotFound,
            ),
            (CatalogError::Offline.into(), ErrorCode::Offline),
            (CatalogError::TimedOut.into(), ErrorCode::TimedOut),
            (
                CatalogError::RateLimited { retry_after: None }.into(),
                ErrorCode::RateLimited,
            ),
            (
                CatalogError::Unavailable("502 Bad Gateway".to_owned()).into(),
                ErrorCode::CatalogueUnavailable,
            ),
            (
                CatalogError::AccessRefused(AccessRefusal::NoToken).into(),
                ErrorCode::TokenMissing,
            ),
            (
                DownloadError::AccessRefused(AccessRefusal::TokenRefused).into(),
                ErrorCode::TokenRefused,
            ),
            (
                DownloadError::AccessRefused(AccessRefusal::TermsNotAccepted).into(),
                ErrorCode::TermsNotAccepted,
            ),
            (ApplicationError::TokenRefused, ErrorCode::TokenRefused),
            (DomainError::InvalidToken.into(), ErrorCode::InvalidToken),
            (
                SecretStoreError::Unavailable("no bus".to_owned()).into(),
                ErrorCode::KeychainUnavailable,
            ),
            (SecretStoreError::Locked.into(), ErrorCode::KeychainLocked),
            (
                SecretStoreError::Failure("the bus hung up".to_owned()).into(),
                ErrorCode::KeychainFailure,
            ),
            (
                DownloadError::NotFound.into(),
                ErrorCode::RemoteFileNotFound,
            ),
            (DownloadError::Offline.into(), ErrorCode::Offline),
            (DownloadError::TimedOut.into(), ErrorCode::TimedOut),
            (
                DownloadError::RateLimited {
                    retry_after: Some(Duration::from_secs(30)),
                }
                .into(),
                ErrorCode::RateLimited,
            ),
            (
                DownloadError::Network("connection reset".to_owned()).into(),
                ErrorCode::NetworkFailure,
            ),
            (
                DownloadError::Storage("read-only file system".to_owned()).into(),
                ErrorCode::DownloadStorageFailure,
            ),
            (ApplicationError::ModelLoaded, ErrorCode::ModelLoaded),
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
                ErrorCode::NotEnoughDiskSpace,
            ),
            (
                ApplicationError::ChecksumMismatch,
                ErrorCode::ChecksumMismatch,
            ),
            (ApplicationError::TransferStopped, ErrorCode::Internal),
            (
                DownloadListError::Storage("disk full".to_owned()).into(),
                ErrorCode::LibraryFailure,
            ),
        ];

        for (error, code) in cases {
            assert_eq!(ErrorCode::from(error.clone()), code, "for {error:?}");
        }
    }

    #[test]
    fn a_reason_has_the_same_code_when_a_model_is_downloaded_imported_or_loaded() {
        let name = || "some name".to_owned();
        let cases = [
            (Reason::CompanionFile, ErrorCode::CompanionFile),
            (Reason::MissingFiles(None), ErrorCode::IncompleteModel),
            (
                Reason::MissingFiles(Some(name())),
                ErrorCode::MissingModelFile,
            ),
            (Reason::DamagedFile, ErrorCode::DamagedFile),
            (Reason::NotChatModel(name()), ErrorCode::NotChatModel),
            (
                Reason::UnknownArchitecture(name()),
                ErrorCode::UnsupportedArchitecture,
            ),
            (
                Reason::UnsupportedQuantization(name()),
                ErrorCode::UnsupportedQuantization,
            ),
            (
                Reason::UnknownTensorType(name()),
                ErrorCode::UnsupportedQuantization,
            ),
            (Reason::NoChatTemplate, ErrorCode::MissingChatTemplate),
            (
                Reason::UnsupportedChatTemplate,
                ErrorCode::UnsupportedChatTemplate,
            ),
            (
                Reason::AccessRefused(AccessRefusal::NoToken),
                ErrorCode::TokenMissing,
            ),
            (
                Reason::AccessRefused(AccessRefusal::TokenRefused),
                ErrorCode::TokenRefused,
            ),
            (
                Reason::AccessRefused(AccessRefusal::TermsNotAccepted),
                ErrorCode::TermsNotAccepted,
            ),
            (Reason::TooLarge(None), ErrorCode::NotEnoughMemory),
        ];

        for (reason, code) in cases {
            let downloaded = ApplicationError::Unusable(reason.clone());
            let imported = LibraryError::Unusable(reason.clone());
            let loaded = InferenceError::Unusable {
                reason,
                details: None,
            };
            assert_eq!(ErrorCode::from(downloaded), code, "{loaded:?}");
            assert_eq!(ErrorCode::from(imported), code, "{loaded:?}");
            assert_eq!(ErrorCode::from(loaded.clone()), code, "{loaded:?}");
        }
    }

    #[test]
    fn codes_cross_to_the_frontend_as_their_snake_case_names() {
        let cases = [
            (ErrorCode::EmptyMessage, "empty_message"),
            (ErrorCode::InvalidModelPath, "invalid_model_path"),
            (ErrorCode::ModelNotFound, "model_not_found"),
            (ErrorCode::UnsupportedFormat, "unsupported_format"),
            (ErrorCode::IncompleteModel, "incomplete_model"),
            (ErrorCode::CompanionFile, "companion_file"),
            (ErrorCode::NotChatModel, "not_chat_model"),
            (ErrorCode::DamagedFile, "damaged_file"),
            (
                ErrorCode::UnsupportedQuantization,
                "unsupported_quantization",
            ),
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
            (ErrorCode::ModelLoaded, "model_loaded"),
            (ErrorCode::Offline, "offline"),
            (ErrorCode::TimedOut, "timed_out"),
            (ErrorCode::RateLimited, "rate_limited"),
            (ErrorCode::RepositoryNotFound, "repository_not_found"),
            (ErrorCode::RemoteFileNotFound, "remote_file_not_found"),
            (ErrorCode::TokenMissing, "token_missing"),
            (ErrorCode::TokenRefused, "token_refused"),
            (ErrorCode::TermsNotAccepted, "terms_not_accepted"),
            (ErrorCode::InvalidToken, "invalid_token"),
            (ErrorCode::KeychainUnavailable, "keychain_unavailable"),
            (ErrorCode::KeychainLocked, "keychain_locked"),
            (ErrorCode::KeychainFailure, "keychain_failure"),
            (ErrorCode::CatalogueUnavailable, "catalogue_unavailable"),
            (ErrorCode::NetworkFailure, "network_failure"),
            (
                ErrorCode::DownloadStorageFailure,
                "download_storage_failure",
            ),
            (ErrorCode::NotEnoughDiskSpace, "not_enough_disk_space"),
            (ErrorCode::ChecksumMismatch, "checksum_mismatch"),
            (ErrorCode::Internal, "internal"),
        ];

        for (code, name) in cases {
            assert_eq!(serde_json::to_value(code).unwrap(), name);
        }
    }

    /// Every code, in declaration order.
    const EVERY_CODE: [ErrorCode; 46] = [
        ErrorCode::EmptyMessage,
        ErrorCode::InvalidModelPath,
        ErrorCode::ModelNotFound,
        ErrorCode::UnsupportedFormat,
        ErrorCode::IncompleteModel,
        ErrorCode::DamagedFile,
        ErrorCode::CompanionFile,
        ErrorCode::NotChatModel,
        ErrorCode::MissingModelFile,
        ErrorCode::UnsupportedArchitecture,
        ErrorCode::UnsupportedQuantization,
        ErrorCode::NotEnoughMemory,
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
        ErrorCode::ModelLoaded,
        ErrorCode::Offline,
        ErrorCode::TimedOut,
        ErrorCode::RateLimited,
        ErrorCode::RepositoryNotFound,
        ErrorCode::RemoteFileNotFound,
        ErrorCode::TokenMissing,
        ErrorCode::TokenRefused,
        ErrorCode::TermsNotAccepted,
        ErrorCode::InvalidToken,
        ErrorCode::KeychainUnavailable,
        ErrorCode::KeychainLocked,
        ErrorCode::KeychainFailure,
        ErrorCode::CatalogueUnavailable,
        ErrorCode::NetworkFailure,
        ErrorCode::DownloadStorageFailure,
        ErrorCode::NotEnoughDiskSpace,
        ErrorCode::ChecksumMismatch,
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
            | ErrorCode::IncompleteModel
            | ErrorCode::DamagedFile
            | ErrorCode::CompanionFile
            | ErrorCode::NotChatModel
            | ErrorCode::MissingModelFile
            | ErrorCode::UnsupportedArchitecture
            | ErrorCode::UnsupportedQuantization
            | ErrorCode::NotEnoughMemory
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
            | ErrorCode::ModelLoaded
            | ErrorCode::Offline
            | ErrorCode::TimedOut
            | ErrorCode::RateLimited
            | ErrorCode::RepositoryNotFound
            | ErrorCode::RemoteFileNotFound
            | ErrorCode::TokenMissing
            | ErrorCode::TokenRefused
            | ErrorCode::TermsNotAccepted
            | ErrorCode::InvalidToken
            | ErrorCode::KeychainUnavailable
            | ErrorCode::KeychainLocked
            | ErrorCode::KeychainFailure
            | ErrorCode::CatalogueUnavailable
            | ErrorCode::NetworkFailure
            | ErrorCode::DownloadStorageFailure
            | ErrorCode::NotEnoughDiskSpace
            | ErrorCode::ChecksumMismatch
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
