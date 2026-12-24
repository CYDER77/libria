//! The [`Account`]: the user's account on the catalogue as the settings
//! screen reaches it. Its calls may wait for the catalogue, or for the user
//! to unlock the keychain, so they run on Tauri's thread pool for blocking
//! work.

use std::sync::Arc;

use libria_application::account::TokenKeeper;
use libria_application::ports::CatalogAccounts;
use libria_application::use_cases;
use libria_domain::{AccessToken, CatalogAccount};
use serde::Serialize;

use crate::ErrorCode;
use crate::error_code::code_of;

/// The token of the user's account, and the catalogue that tells whose it
/// is. Shared by every command (`Sync`).
pub struct Account {
    keeper: Arc<TokenKeeper>,
    accounts: Box<dyn CatalogAccounts + Send + Sync>,
    pages: TokenPagesView,
}

/// The user's account, as the page shows it. The token never crosses back
/// to the page.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountView {
    /// The account's name.
    pub name: String,
    /// Whether the token may read gated repositories: LibrIA needs it for
    /// nothing else.
    pub reads_gated: bool,
}

/// The pages of the catalogue's site where the user makes a token, and sees
/// and revokes theirs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TokenPagesView {
    /// Makes a token that can only read.
    pub create: String,
    /// Lists the user's tokens, to revoke one or change what it may do.
    pub manage: String,
}

impl From<CatalogAccount> for AccountView {
    fn from(account: CatalogAccount) -> Self {
        Self {
            name: account.name,
            reads_gated: account.reads_gated,
        }
    }
}

impl Account {
    /// The account whose token `keeper` keeps, checked with `accounts`; the
    /// user makes and revokes tokens on `pages`.
    pub fn new(
        keeper: Arc<TokenKeeper>,
        accounts: impl CatalogAccounts + Send + Sync + 'static,
        pages: TokenPagesView,
    ) -> Self {
        Self {
            keeper,
            accounts: Box::new(accounts),
            pages,
        }
    }

    /// Where the user makes and revokes tokens.
    pub fn token_pages(&self) -> TokenPagesView {
        self.pages.clone()
    }

    /// The account of the token kept, or `None` when there is none. Asks the
    /// keychain, never the catalogue.
    pub fn read(&self) -> Result<Option<AccountView>, ErrorCode> {
        let account = use_cases::saved_account(&self.keeper).map_err(code_of)?;
        Ok(account.map(AccountView::from))
    }

    /// Checks `token`, as the user pasted it, with the catalogue, and keeps it
    /// when it is accepted. Gives its account.
    pub fn save_token(&self, token: &str) -> Result<AccountView, ErrorCode> {
        use_cases::save_token(&self.keeper, self.accounts.as_ref(), token)
            .map(AccountView::from)
            .map_err(code_of)
    }

    /// Asks the catalogue whether it still accepts the token kept, and gives
    /// its account as it is now, or `None` when there is no token.
    pub fn check_token(&self) -> Result<Option<AccountView>, ErrorCode> {
        let account =
            use_cases::check_token(&self.keeper, self.accounts.as_ref()).map_err(code_of)?;
        Ok(account.map(AccountView::from))
    }

    /// Deletes the token kept.
    pub fn delete_token(&self) -> Result<(), ErrorCode> {
        use_cases::delete_token(&self.keeper).map_err(code_of)
    }
}

/// The token `keeper` keeps, for the catalogue. A keychain that does not
/// give it leaves the user without one: the log says why, and so does the
/// settings screen, where the refusal of a gated repository leads.
pub(crate) fn token_kept(keeper: &TokenKeeper) -> Option<AccessToken> {
    keeper.token().unwrap_or_else(|error| {
        tracing::warn!("no token for the catalogue: {error}");
        None
    })
}

#[cfg(test)]
mod tests {
    use libria_application::fakes::{FakeCatalogAccounts, FakeSecretStore};
    use libria_application::ports::{SecretStore, SecretStoreError};

    use super::*;
    use crate::logging::capture::log_of;

    /// The account whose token `store` keeps, of a catalogue where "hf_nico"
    /// is nico's.
    fn account(store: &FakeSecretStore) -> Account {
        let accounts = FakeCatalogAccounts::default().with_account(
            AccessToken::new("hf_nico").unwrap(),
            CatalogAccount {
                name: "nico".to_owned(),
                reads_gated: true,
            },
        );
        let pages = TokenPagesView {
            create: "https://hub.example/new".to_owned(),
            manage: "https://hub.example/tokens".to_owned(),
        };
        Account::new(Arc::new(TokenKeeper::new(store.clone())), accounts, pages)
    }

    #[test]
    fn a_token_is_saved_checked_and_deleted_and_only_its_account_crosses() {
        let store = FakeSecretStore::default();
        let account = account(&store);
        let nico = AccountView {
            name: "nico".to_owned(),
            reads_gated: true,
        };
        assert_eq!(account.read(), Ok(None));

        let saved = account.save_token("hf_nico").unwrap();

        assert_eq!(
            serde_json::to_value(&saved).unwrap(),
            serde_json::json!({ "name": "nico", "readsGated": true })
        );
        assert_eq!(account.read(), Ok(Some(nico.clone())));
        let kept = store.read().unwrap().map(|saved| saved.token);
        assert_eq!(token_kept(&account.keeper), kept);
        assert_eq!(account.check_token(), Ok(Some(nico)));
        assert_eq!(account.delete_token(), Ok(()));
        assert_eq!(account.read(), Ok(None));
    }

    #[test]
    fn what_goes_wrong_with_a_token_crosses_as_its_code() {
        let store = FakeSecretStore::default();
        let account = account(&store);

        assert_eq!(
            account.save_token("hf_unknown"),
            Err(ErrorCode::TokenRefused)
        );
        assert_eq!(account.save_token("  "), Err(ErrorCode::InvalidToken));
        store.fail_with(Some(SecretStoreError::Locked));
        assert_eq!(
            account.save_token("hf_nico"),
            Err(ErrorCode::KeychainLocked)
        );
        assert_eq!(account.delete_token(), Err(ErrorCode::KeychainLocked));
    }

    #[test]
    fn a_keychain_that_does_not_answer_gives_no_token_and_says_why_in_the_log() {
        let failure = SecretStoreError::Unavailable("no session bus".to_owned());
        let keeper = TokenKeeper::new(FakeSecretStore::failing(failure));

        let log = log_of(|| assert_eq!(token_kept(&keeper), None));

        assert!(log.contains("no session bus"), "{log}");
    }
}
