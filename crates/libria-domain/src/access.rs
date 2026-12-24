use std::fmt;

use crate::DomainError;

/// Whether the user may download the files of a repository, as far as is
/// known. Most repositories are open to all; a gated one lets in the
/// accounts that accepted its publisher's terms.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Access {
    /// The user may: anyone may, or their account was let in.
    Granted,
    /// The repository is gated, and the catalogue was not asked yet whether
    /// it lets the user's account in.
    NotChecked,
    /// The user may not, for this reason.
    Refused(AccessRefusal),
}

impl Access {
    /// What is known of the access to a repository, `gated` or not, before
    /// the catalogue is asked about the user's account: without a token
    /// (`has_token`), there is no account it could let in.
    pub fn before_asking(gated: bool, has_token: bool) -> Self {
        match (gated, has_token) {
            (false, _) => Self::Granted,
            (true, false) => Self::Refused(AccessRefusal::NoToken),
            (true, true) => Self::NotChecked,
        }
    }
}

/// Why the catalogue does not let the user download the files of a gated
/// repository: each has its own remedy.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AccessRefusal {
    /// LibrIA has no token to tell the catalogue whose account it acts for.
    NoToken,
    /// The catalogue does not accept the token: it expired, was revoked, or
    /// may not read gated repositories.
    TokenRefused,
    /// The token is good, but its account was not let in: the user has not
    /// accepted the terms on the model's page, or the publisher has not
    /// approved them yet.
    TermsNotAccepted,
}

/// The secret that stands for the user's account on the catalogue, which
/// they made there and pasted into LibrIA.
///
/// Whoever holds it can act for the account, so it is never written out:
/// `Debug` hides it, there is no `Display`, and only [`Self::expose`] gives
/// it, for the keychain and for the catalogue itself.
#[derive(Clone, PartialEq, Eq)]
pub struct AccessToken(String);

impl AccessToken {
    /// The token in `text`, as the user pasted it: the white space around it
    /// is dropped. [`DomainError::InvalidToken`] when what is left cannot be
    /// one: nothing, several words, or characters no token has.
    pub fn new(text: &str) -> Result<Self, DomainError> {
        let token = text.trim();
        // It travels in an HTTP header, which takes visible ASCII only.
        if token.is_empty() || !token.bytes().all(|byte| byte.is_ascii_graphic()) {
            return Err(DomainError::InvalidToken);
        }
        Ok(Self(token.to_owned()))
    }

    /// The secret itself. Never log it, show it, or put it in an error.
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for AccessToken {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("AccessToken(hidden)")
    }
}

/// The user's account on the catalogue, as the catalogue describes the one a
/// token stands for.
///
/// The fields are public because it is plain data: no rule links them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CatalogAccount {
    /// The account's name, to show the user which one it is.
    pub name: String,
    /// Whether the token may read the gated repositories the account was let
    /// into. A token made with permissions chosen one by one may not: the
    /// catalogue then refuses these repositories whatever terms the user
    /// accepted.
    pub reads_gated: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn anyone_may_download_from_a_repository_that_is_not_gated() {
        assert_eq!(Access::before_asking(false, false), Access::Granted);
        assert_eq!(Access::before_asking(false, true), Access::Granted);
    }

    #[test]
    fn without_a_token_a_gated_repository_is_refused_before_it_is_asked() {
        assert_eq!(
            Access::before_asking(true, false),
            Access::Refused(AccessRefusal::NoToken)
        );
    }

    #[test]
    fn with_a_token_only_the_catalogue_can_tell_whether_a_gated_repository_is_open() {
        assert_eq!(Access::before_asking(true, true), Access::NotChecked);
    }

    #[test]
    fn a_token_is_kept_without_the_white_space_pasted_around_it() {
        let token = AccessToken::new("  hf_AbC123\n").unwrap();

        assert_eq!(token.expose(), "hf_AbC123");
    }

    #[test]
    fn a_text_that_cannot_be_a_token_is_rejected() {
        for wrong in ["", " \n", "hf_one hf_two", "hf_é", "hf_a\u{7f}b", "hf_a\nb"] {
            assert_eq!(
                AccessToken::new(wrong),
                Err(DomainError::InvalidToken),
                "{wrong:?}"
            );
        }
    }

    #[test]
    fn a_token_is_hidden_when_it_is_printed_for_debugging() {
        let token = AccessToken::new("hf_AbC123").unwrap();

        assert_eq!(format!("{token:?}"), "AccessToken(hidden)");
    }
}
