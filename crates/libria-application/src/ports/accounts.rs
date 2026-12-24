use libria_domain::{AccessToken, CatalogAccount};

use super::CatalogError;

/// The port through which the application learns whose account on the
/// catalogue a token stands for. Every call blocks until it is done.
pub trait CatalogAccounts {
    /// The account `token` stands for, or `None` when the catalogue does not
    /// accept the token: it never was one, it expired, or it was revoked.
    fn account_of(&self, token: &AccessToken) -> Result<Option<CatalogAccount>, CatalogError>;
}
