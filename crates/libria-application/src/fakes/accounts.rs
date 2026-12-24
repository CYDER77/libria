use libria_domain::{AccessToken, CatalogAccount};

use crate::ports::{CatalogAccounts, CatalogError};

/// The accounts of a pretend catalogue: the tokens a test gives it, each with
/// its account. Any other token is refused. It can be told to fail.
#[derive(Debug, Default)]
pub struct FakeCatalogAccounts {
    accounts: Vec<(AccessToken, CatalogAccount)>,
    failure: Option<CatalogError>,
}

impl FakeCatalogAccounts {
    /// The same catalogue, where `token` stands for `account`.
    pub fn with_account(mut self, token: AccessToken, account: CatalogAccount) -> Self {
        self.accounts.push((token, account));
        self
    }

    /// A catalogue that fails every call with `error`, as when it cannot be
    /// reached.
    pub fn failing(error: CatalogError) -> Self {
        Self {
            failure: Some(error),
            ..Self::default()
        }
    }
}

impl CatalogAccounts for FakeCatalogAccounts {
    fn account_of(&self, token: &AccessToken) -> Result<Option<CatalogAccount>, CatalogError> {
        if let Some(error) = &self.failure {
            return Err(error.clone());
        }
        let known = self.accounts.iter().find(|(known, _)| known == token);
        Ok(known.map(|(_, account)| account.clone()))
    }
}
