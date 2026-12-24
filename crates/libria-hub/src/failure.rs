use std::error::Error;
use std::time::Duration;

use hf_hub::HFError;
use libria_application::ports::{CatalogError, DownloadError};
use libria_domain::AccessRefusal;

/// What went wrong with a request to the hub, in terms both ports share.
/// Each port turns it into its own error, so `hf-hub` and reqwest errors
/// are read in one place.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Failure {
    /// Nothing is at this address, or it is private: without a token, the
    /// hub answers both the same way.
    NotFound,
    /// The repository is gated, and the hub does not let the user in.
    Refused(AccessRefusal),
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

/// Who the hub was told is asking, on which the meaning of a refusal
/// depends.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Asked {
    /// No one.
    Anonymously,
    /// The user's account, by its token: only for a repository the hub said
    /// is gated.
    WithToken,
}

/// The error code the hub gives, in its `X-Error-Code` header, when the
/// file asked for belongs to a gated repository.
pub(crate) const GATED_REPO: &str = "GatedRepo";

impl Failure {
    /// Reads an error from `hf-hub`, whose request was `asked` so.
    pub(crate) fn from_hf(error: &HFError, asked: Asked) -> Self {
        match error {
            HFError::RepoNotFound { .. }
            | HFError::EntryNotFound { .. }
            | HFError::RevisionNotFound { .. } => Self::NotFound,
            HFError::RateLimited { retry_after, .. } => Self::RateLimited(*retry_after),
            HFError::AuthRequired { context }
            | HFError::Forbidden { context }
            | HFError::Http { context } => Self::from_status(
                context.status.as_u16(),
                context.error_code.as_deref(),
                None,
                describe(error),
                asked,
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
    /// own `error_code`, how long it asked to wait, a `message` for the log,
    /// and how it was `asked`.
    pub(crate) fn from_status(
        status: u16,
        error_code: Option<&str>,
        retry_after: Option<Duration>,
        message: String,
        asked: Asked,
    ) -> Self {
        let gated = error_code == Some(GATED_REPO);
        match status {
            // The hub answers a token it does not accept as it does no token
            // at all: that one was sent is what makes it refused.
            401 if asked == Asked::WithToken => Self::Refused(AccessRefusal::TokenRefused),
            // It knows the account, which was not let in.
            403 if asked == Asked::WithToken && gated => {
                Self::Refused(AccessRefusal::TermsNotAccepted)
            }
            // Or the token itself may not read gated repositories, as one
            // whose permissions were chosen one by one.
            403 if asked == Asked::WithToken => Self::Refused(AccessRefusal::TokenRefused),
            // Without a token the hub answers 401 both for a gated file and
            // for a repository that is missing or private; only its error
            // code tells them apart.
            401 | 403 if gated => Self::Refused(AccessRefusal::NoToken),
            401 | 403 | 404 => Self::NotFound,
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
            Failure::NotFound => Self::RepositoryNotFound,
            Failure::Refused(refusal) => Self::AccessRefused(refusal),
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
            Failure::Refused(refusal) => Self::AccessRefused(refusal),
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
        Failure::from_status(
            code,
            error_code,
            None,
            "body".to_owned(),
            Asked::Anonymously,
        )
    }

    #[test]
    fn without_a_token_a_repository_is_gated_only_when_the_hub_says_so() {
        let no_token = Failure::Refused(AccessRefusal::NoToken);

        assert_eq!(status(401, Some(GATED_REPO)), no_token);
        assert_eq!(status(403, Some(GATED_REPO)), no_token);
        assert_eq!(status(401, None), Failure::NotFound);
        assert_eq!(status(403, None), Failure::NotFound);
        assert_eq!(status(404, Some("EntryNotFound")), Failure::NotFound);
    }

    #[test]
    fn with_a_token_a_refusal_is_the_token_s_or_the_account_s() {
        let refusal = |code, error_code| {
            let message = "body".to_owned();
            Failure::from_status(code, error_code, None, message, Asked::WithToken)
        };
        let token_refused = Failure::Refused(AccessRefusal::TokenRefused);

        assert_eq!(refusal(401, Some(GATED_REPO)), token_refused);
        assert_eq!(refusal(401, None), token_refused);
        assert_eq!(refusal(403, None), token_refused);
        assert_eq!(
            refusal(403, Some(GATED_REPO)),
            Failure::Refused(AccessRefusal::TermsNotAccepted)
        );
        assert_eq!(refusal(404, None), Failure::NotFound);
    }

    #[test]
    fn too_many_requests_keeps_the_wait_the_hub_asked_for() {
        let wait = Some(Duration::from_secs(7));

        assert_eq!(
            Failure::from_status(429, None, wait, String::new(), Asked::Anonymously),
            Failure::RateLimited(wait)
        );
    }

    #[test]
    fn another_status_is_a_hub_failure_with_its_code_for_the_log() {
        assert_eq!(status(408, None), Failure::TimedOut);
        assert_eq!(status(503, None), Failure::Hub("HTTP 503: body".to_owned()));
    }
}
