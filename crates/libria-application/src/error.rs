use libria_domain::{DomainError, Reason};

use crate::ports::{
    CatalogError, DownloadError, DownloadListError, InferenceError, LibraryError, RepositoryError,
    SecretStoreError,
};

/// Why a use case failed: a domain rule was broken, a port failed, or the
/// use case itself could not finish.
///
/// The `#[error]` texts are for logs and developers only. User-visible
/// text goes through the i18n layer, keyed on the variant.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ApplicationError {
    /// A domain rule refused the request, for example a blank message.
    #[error(transparent)]
    Domain(#[from] DomainError),
    /// The inference engine failed.
    #[error(transparent)]
    Inference(#[from] InferenceError),
    /// The conversation repository failed, or has no conversation with the
    /// requested id.
    #[error(transparent)]
    Repository(#[from] RepositoryError),
    /// The model finished its reply without writing any text, so there is
    /// no assistant message to keep.
    #[error("the model finished without writing any text")]
    EmptyReply,
    /// The conversation already waits for a reply, queued or being
    /// written: its next message must wait until that reply ends.
    #[error("a reply is already queued or being written for this conversation")]
    ReplyPending,
    /// The model cannot change while a reply is queued or being written:
    /// those replies were asked of the model loaded now.
    #[error("a reply is queued or being written with the current model")]
    ModelInUse,
    /// The model is the one loaded now, which the engine reads from its
    /// file: another one must be loaded before it leaves the library.
    #[error("the model is loaded now")]
    ModelLoaded,
    /// Another model is still loading.
    #[error("a model is already loading")]
    ModelLoading,
    /// The model catalogue failed, or has no repository with the requested
    /// id.
    #[error(transparent)]
    Catalog(#[from] CatalogError),
    /// A model file could not be downloaded.
    #[error(transparent)]
    Download(#[from] DownloadError),
    /// The library of model files failed, or has no model with the
    /// requested path.
    #[error(transparent)]
    Library(#[from] LibraryError),
    /// The list of downloads kept for the app's next start could not be
    /// read or written.
    #[error(transparent)]
    DownloadList(#[from] DownloadListError),
    /// The keychain that keeps the token of the user's account on the
    /// catalogue failed, or there is none.
    #[error(transparent)]
    SecretStore(#[from] SecretStoreError),
    /// The catalogue does not accept the token the user gave: it is not one,
    /// it expired, or it was revoked.
    #[error("the catalogue refused the token")]
    TokenRefused,
    /// The disk has too little free space for the rest of the model's
    /// files, so the download was not started.
    #[error("{needed_bytes} bytes are needed on disk but only {available_bytes} are free")]
    NotEnoughDiskSpace {
        /// The bytes still to download.
        needed_bytes: u64,
        /// The bytes free on the disk.
        available_bytes: u64,
    },
    /// A downloaded file's checksum is not the one the catalogue gave: the
    /// file was damaged or changed on the way, so it was deleted.
    #[error("the downloaded file's checksum does not match the catalogue's")]
    ChecksumMismatch,
    /// The first bytes of a model being downloaded show that LibrIA cannot
    /// run it, for this reason: the download was stopped and what arrived
    /// deleted. Asking again would end the same way.
    #[error("the model being downloaded cannot be run: {0:?}")]
    Unusable(Reason),
    /// The transfer of a download stopped without saying how it ended: a
    /// bug in the downloader. What arrived is kept, and the download can
    /// be tried again.
    #[error("the transfer stopped unexpectedly")]
    TransferStopped,
}
