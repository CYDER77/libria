use libria_domain::{AccessToken, CatalogAccount};

/// The port through which the application keeps the token of the user's
/// account on the catalogue, in the one place made for secrets: the
/// operating system's keychain. Every call blocks until it is done, which
/// may take as long as the user takes to unlock the keychain.
///
/// The token is kept nowhere else: an implementation that cannot reach its
/// keychain says so, and never falls back on a file.
pub trait SecretStore {
    /// The token kept, with the account it stands for, or `None` when there
    /// is none.
    fn read(&self) -> Result<Option<SavedToken>, SecretStoreError>;

    /// Keeps `saved`, in place of the token kept before.
    fn save(&self, saved: &SavedToken) -> Result<(), SecretStoreError>;

    /// Deletes the token kept, and the account's name with it. Nothing to
    /// delete is not an error.
    fn delete(&self) -> Result<(), SecretStoreError>;
}

/// The token of the user's account, and what the catalogue said of the
/// account when the token was last checked: kept beside it, so that showing
/// the account's name asks the catalogue nothing.
///
/// The fields are public because it is plain data: no rule links them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SavedToken {
    /// The secret.
    pub token: AccessToken,
    /// The account it stands for.
    pub account: CatalogAccount,
}

/// Why the keychain could not keep or give the token. Adapters translate
/// their library's errors into these variants, without the secret.
///
/// The `#[error]` texts are for logs and developers only. User-visible
/// text goes through the i18n layer, keyed on the variant.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SecretStoreError {
    /// The system has no keychain, or none that answers. The text comes from
    /// the underlying library and is meant for logs, never shown as is.
    #[error("no keychain is available: {0}")]
    Unavailable(String),
    /// The keychain is locked, and the user did not unlock it when asked.
    #[error("the keychain is locked")]
    Locked,
    /// The keychain failed. The text comes from the underlying library and
    /// is meant for logs, never shown as is.
    #[error("keychain failure: {0}")]
    Failure(String),
}
