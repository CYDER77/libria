use libria_domain::DomainError;

use crate::ports::{InferenceError, RepositoryError};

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
    /// Another model is still loading.
    #[error("a model is already loading")]
    ModelLoading,
}
