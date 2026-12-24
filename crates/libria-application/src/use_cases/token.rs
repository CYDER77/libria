//! What the user does with the token of their account on the catalogue:
//! [`save_token`] checks it and keeps it, [`check_token`] checks the one
//! kept again, [`saved_account`] tells whose it is, and [`delete_token`]
//! forgets it. Only the first two go online, and only when the user asks.

use libria_domain::{AccessToken, CatalogAccount};

use crate::ApplicationError;
use crate::account::TokenKeeper;
use crate::ports::{CatalogAccounts, SavedToken};

/// Use case: the user pasted `text` as the token of their account. Asks the
/// catalogue whose it is, keeps it with the account's name, in place of the
/// one before, and gives the account.
///
/// A token the catalogue refuses ([`ApplicationError::TokenRefused`]), or
/// could not check, is not kept: the one before stays.
pub fn save_token(
    keeper: &TokenKeeper,
    accounts: &dyn CatalogAccounts,
    text: &str,
) -> Result<CatalogAccount, ApplicationError> {
    let token = AccessToken::new(text)?;
    keep_if_accepted(keeper, accounts, token)
}

/// Use case: the user asks whether the catalogue still accepts the token
/// kept. Gives the account as the catalogue describes it now, which is kept
/// too, or `None` when there is no token. A token refused
/// ([`ApplicationError::TokenRefused`]) stays, for the user to replace or
/// delete.
pub fn check_token(
    keeper: &TokenKeeper,
    accounts: &dyn CatalogAccounts,
) -> Result<Option<CatalogAccount>, ApplicationError> {
    match keeper.saved()? {
        Some(saved) => keep_if_accepted(keeper, accounts, saved.token).map(Some),
        None => Ok(None),
    }
}

/// Asks the catalogue whose `token` is, and keeps it with its account, unless
/// the catalogue refuses it.
fn keep_if_accepted(
    keeper: &TokenKeeper,
    accounts: &dyn CatalogAccounts,
    token: AccessToken,
) -> Result<CatalogAccount, ApplicationError> {
    let account = accounts
        .account_of(&token)?
        .ok_or(ApplicationError::TokenRefused)?;
    keeper.save(SavedToken {
        token,
        account: account.clone(),
    })?;
    Ok(account)
}

/// Use case: the user looks at their account. Gives the one the token kept
/// stands for, as the catalogue described it when it was last checked, or
/// `None` when there is no token. Asks the catalogue nothing.
pub fn saved_account(keeper: &TokenKeeper) -> Result<Option<CatalogAccount>, ApplicationError> {
    Ok(keeper.saved()?.map(|saved| saved.account))
}

/// Use case: the user deletes the token. The catalogue still accepts it: only
/// the user can revoke it, there.
pub fn delete_token(keeper: &TokenKeeper) -> Result<(), ApplicationError> {
    Ok(keeper.delete()?)
}

#[cfg(test)]
mod tests {
    use libria_domain::DomainError;

    use super::*;
    use crate::fakes::{FakeCatalogAccounts, FakeSecretStore};
    use crate::ports::{CatalogError, SecretStore, SecretStoreError};

    fn token(text: &str) -> AccessToken {
        AccessToken::new(text).unwrap()
    }

    fn account(name: &str) -> CatalogAccount {
        CatalogAccount {
            name: name.to_owned(),
            reads_gated: true,
        }
    }

    fn saved(text: &str, name: &str) -> SavedToken {
        SavedToken {
            token: token(text),
            account: account(name),
        }
    }

    /// A catalogue where "hf_one" is nico's token.
    fn accounts() -> FakeCatalogAccounts {
        FakeCatalogAccounts::default().with_account(token("hf_one"), account("nico"))
    }

    #[test]
    fn a_token_the_catalogue_accepts_is_kept_with_its_account() {
        let store = FakeSecretStore::default();
        let keeper = TokenKeeper::new(store.clone());

        let given = save_token(&keeper, &accounts(), " hf_one\n");

        assert_eq!(given, Ok(account("nico")));
        assert_eq!(store.read(), Ok(Some(saved("hf_one", "nico"))));
        assert_eq!(saved_account(&keeper), Ok(Some(account("nico"))));
    }

    #[test]
    fn a_token_the_catalogue_refuses_or_could_not_check_is_not_kept() {
        let store = FakeSecretStore::holding(saved("hf_before", "zoe"));
        let keeper = TokenKeeper::new(store.clone());
        let offline = FakeCatalogAccounts::failing(CatalogError::Offline);

        assert_eq!(
            save_token(&keeper, &accounts(), "hf_wrong"),
            Err(ApplicationError::TokenRefused)
        );
        assert_eq!(
            save_token(&keeper, &offline, "hf_one"),
            Err(CatalogError::Offline.into())
        );
        assert_eq!(store.read(), Ok(Some(saved("hf_before", "zoe"))));
    }

    #[test]
    fn a_text_that_is_no_token_is_not_sent_to_the_catalogue() {
        let keeper = TokenKeeper::new(FakeSecretStore::default());
        let offline = FakeCatalogAccounts::failing(CatalogError::Offline);

        assert_eq!(
            save_token(&keeper, &offline, "not a token"),
            Err(DomainError::InvalidToken.into())
        );
    }

    #[test]
    fn a_keychain_that_does_not_take_the_token_says_so() {
        let locked = FakeSecretStore::failing(SecretStoreError::Locked);

        assert_eq!(
            save_token(&TokenKeeper::new(locked), &accounts(), "hf_one"),
            Err(SecretStoreError::Locked.into())
        );
    }

    #[test]
    fn checking_the_token_again_keeps_what_the_catalogue_says_now() {
        let store = FakeSecretStore::holding(saved("hf_one", "old-name"));
        let keeper = TokenKeeper::new(store.clone());

        assert_eq!(check_token(&keeper, &accounts()), Ok(Some(account("nico"))));
        assert_eq!(store.read(), Ok(Some(saved("hf_one", "nico"))));
    }

    #[test]
    fn a_token_the_catalogue_no_longer_accepts_is_refused_and_stays() {
        let store = FakeSecretStore::holding(saved("hf_revoked", "nico"));
        let keeper = TokenKeeper::new(store.clone());

        assert_eq!(
            check_token(&keeper, &accounts()),
            Err(ApplicationError::TokenRefused)
        );
        assert_eq!(store.read(), Ok(Some(saved("hf_revoked", "nico"))));
    }

    #[test]
    fn without_a_token_there_is_no_account_and_nothing_to_check() {
        let keeper = TokenKeeper::new(FakeSecretStore::default());
        let offline = FakeCatalogAccounts::failing(CatalogError::Offline);

        assert_eq!(saved_account(&keeper), Ok(None));
        assert_eq!(check_token(&keeper, &offline), Ok(None));
    }

    #[test]
    fn a_token_deleted_leaves_no_account() {
        let store = FakeSecretStore::holding(saved("hf_one", "nico"));
        let keeper = TokenKeeper::new(store.clone());

        delete_token(&keeper).unwrap();

        assert_eq!(store.read(), Ok(None));
        assert_eq!(saved_account(&keeper), Ok(None));
    }
}
