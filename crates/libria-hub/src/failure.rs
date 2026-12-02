use std::error::Error;
use std::time::Duration;

use hf_hub::HFError;
use libria_application::ports::{CatalogError, DownloadError};

/// What went wrong with a request to the hub, in terms both ports share.
/// Each port turns it into its own error, so `hf-hub` and reqwest errors
/// are read in one place.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Failure {
    /// Nothing is at this address, or it is private: without a token, the
    /// hub answers both the same way.
    NotFound,
    /// The repository is gated and the user was not granted access.
    Gated,
    /// The hub could not be reached at all.
    Offline,
    /// The hub was reached but stopped answering.
    TimedOut,
    /// The hub refuses requests for a while, and may say how long.
    RateLimited(Option<Duration>),
    /// The connection failed or dropped. The text is for the log.
    Network(String),
    /// The hub failed, or gave an answer that could not be read. The text
    /// is for the log.
    Hub(String),
}

/// The error code the hub gives, in its `X-Error-Code` header, when the
/// file asked for belongs to a gated repository.
pub(crate) const GATED_REPO: &str = "GatedRepo";

impl Failure {
    /// Reads an error from `hf-hub`.
    pub(crate) fn from_hf(error: &HFError) -> Self {
        match error {
            HFError::RepoNotFound { .. }
            | HFError::EntryNotFound { .. }
            | HFError::RevisionNotFound { .. } => Self::NotFound,
            HFError::AuthRequired { context } => {
                Self::from_status(401, context.error_code.as_deref(), None, describe(error))
            }
            HFError::Forbidden { .. } => Self::Gated,
            HFError::RateLimited { retry_after, .. } => Self::RateLimited(*retry_after),
            HFError::Http { context } => Self::from_status(
                context.status.as_u16(),
                context.error_code.as_deref(),
                None,
                describe(error),
            ),
            HFError::Request { source, .. } => Self::from_http(source),
            HFError::Xet { .. } => Self::Network(describe(error)),
            _ => Self::Hub(describe(error)),
        }
    }

    /// Reads an error of the HTTP client: the request got no answer, or
    /// its answer broke off.
    pub(crate) fn from_http(error: &reqwest::Error) -> Self {
        if error.is_timeout() {
            Self::TimedOut
        } else if error.is_connect() {
            Self::Offline
        } else {
            Self::Network(describe(error))
        }
    }

    /// Reads an answer that is not a success: its HTTP `status`, the hub's
    /// own `error_code`, how long it asked to wait, and a `message` for
    /// the log.
    pub(crate) fn from_status(
        status: u16,
        error_code: Option<&str>,
        retry_after: Option<Duration>,
        message: String,
    ) -> Self {
        match status {
            // Without a token the hub answers 401 both for a gated file and
            // for a repository that is missing or private; only its error
            // code tells them apart.
            401 if error_code == Some(GATED_REPO) => Self::Gated,
            401 | 404 => Self::NotFound,
            403 => Self::Gated,
            408 => Self::TimedOut,
            429 => Self::RateLimited(retry_after),
            _ => Self::Hub(format!("HTTP {status}: {message}")),
        }
    }
}

/// `error` and the errors that caused it, for the log: reqwest's own text
/// leaves the cause out.
pub(crate) fn describe(error: &(dyn Error + 'static)) -> String {
    let mut text = error.to_string();
    let mut source = error.source();
    while let Some(cause) = source {
        let cause_text = cause.to_string();
        if !text.contains(&cause_text) {
            text.push_str(": ");
            text.push_str(&cause_text);
        }
        source = cause.source();
    }
    text
}

impl From<Failure> for CatalogError {
    fn from(failure: Failure) -> Self {
        match failure {
            // Listing never needs the access a gated repository asks for,
            // so a refusal means the repository is private.
            Failure::NotFound | Failure::Gated => Self::RepositoryNotFound,
            Failure::Offline => Self::Offline,
            Failure::TimedOut => Self::TimedOut,
            Failure::RateLimited(retry_after) => Self::RateLimited { retry_after },
            Failure::Network(text) | Failure::Hub(text) => Self::Unavailable(text),
        }
    }
}

impl From<Failure> for DownloadError {
    fn from(failure: Failure) -> Self {
        match failure {
            Failure::NotFound => Self::NotFound,
            Failure::Gated => Self::AccessDenied,
            Failure::Offline => Self::Offline,
            Failure::TimedOut => Self::TimedOut,
            Failure::RateLimited(retry_after) => Self::RateLimited { retry_after },
            Failure::Network(text) | Failure::Hub(text) => Self::Network(text),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn status(code: u16, error_code: Option<&str>) -> Failure {
        Failure::from_status(code, error_code, None, "body".to_owned())
    }

    #[test]
    fn a_refusal_is_gated_only_when_the_hub_says_so() {
        assert_eq!(status(401, Some(GATED_REPO)), Failure::Gated);
        assert_eq!(status(401, None), Failure::NotFound);
        assert_eq!(status(403, None), Failure::Gated);
        assert_eq!(status(404, Some("EntryNotFound")), Failure::NotFound);
    }

    #[test]
    fn too_many_requests_keeps_the_wait_the_hub_asked_for() {
        let wait = Some(Duration::from_secs(7));

        assert_eq!(
            Failure::from_status(429, None, wait, String::new()),
            Failure::RateLimited(wait)
        );
    }

    #[test]
    fn another_status_is_a_hub_failure_with_its_code_for_the_log() {
        assert_eq!(status(408, None), Failure::TimedOut);
        assert_eq!(status(503, None), Failure::Hub("HTTP 503: body".to_owned()));
    }

    #[test]
    fn a_gated_listing_means_a_private_repository_and_a_gated_download_is_access_denied() {
        assert_eq!(
            CatalogError::from(Failure::Gated),
            CatalogError::RepositoryNotFound
        );
        assert_eq!(
            DownloadError::from(Failure::Gated),
            DownloadError::AccessDenied
        );
    }
}
