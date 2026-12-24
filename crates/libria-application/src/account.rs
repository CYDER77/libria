//! The user's account on the catalogue, as the app knows it while it runs:
//! the [`TokenKeeper`], which asks the keychain for the token once and
//! remembers its answer.

use std::sync::{Mutex, MutexGuard, PoisonError};

use libria_domain::AccessToken;

use crate::ports::{SavedToken, SecretStore, SecretStoreError};

/// What the keychain answered when it was read.
type Answer = Result<Option<SavedToken>, SecretStoreError>;

/// The one way to the token of the user's account. It reads the keychain the
/// first time the token is needed, never before, and remembers the answer:
/// a locked keychain asks the user for a password, once and not at every
/// search. The token stays in the app's memory and in the keychain, nowhere
/// else.
///
/// Shared by the threads that search, download and show the settings: while
/// one waits for the keychain, the others wait for its answer.
pub struct TokenKeeper {
    store: Box<dyn SecretStore + Send + Sync>,
    // `None` until the keychain is read.
    known: Mutex<Option<Answer>>,
}

impl TokenKeeper {
    /// A keeper of the token `store` keeps, which it does not read yet.
    pub fn new(store: impl SecretStore + Send + Sync + 'static) -> Self {
        Self {
            store: Box::new(store),
            known: Mutex::new(None),
        }
    }

    /// The token to show the catalogue, or `None` when the user gave none.
    /// A keychain that failed is not asked again: the user may just have
    /// declined to unlock it.
    pub fn token(&self) -> Result<Option<AccessToken>, SecretStoreError> {
        let mut known = self.known();
        let answer = known.get_or_insert_with(|| self.store.read());
        Ok(answer.clone()?.map(|saved| saved.token))
    }

    /// The token and its account, for the user who looks at their account: a
    /// keychain that failed before is asked again.
    pub(crate) fn saved(&self) -> Answer {
        let mut known = self.known();
        if let Some(answer @ Ok(_)) = &*known {
            return answer.clone();
        }
        known.insert(self.store.read()).clone()
    }

    /// Keeps `saved`, in place of the token before.
    pub(crate) fn save(&self, saved: SavedToken) -> Result<(), SecretStoreError> {
        let mut known = self.known();
        self.store.save(&saved)?;
        *known = Some(Ok(Some(saved)));
        Ok(())
    }

    /// Deletes the token, which is not shown to the catalogue any more.
    pub(crate) fn delete(&self) -> Result<(), SecretStoreError> {
        let mut known = self.known();
        self.store.delete()?;
        *known = Some(Ok(None));
        Ok(())
    }

    /// What is remembered. A thread that panicked while holding it leaves it
    /// whole: it is replaced at once, never changed in place.
    fn known(&self) -> MutexGuard<'_, Option<Answer>> {
        self.known.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[cfg(test)]
mod tests {
    use libria_domain::CatalogAccount;

    use super::*;
    use crate::fakes::FakeSecretStore;

    fn token(text: &str) -> AccessToken {
        AccessToken::new(text).unwrap()
    }

    fn saved(text: &str) -> SavedToken {
        SavedToken {
            token: token(text),
            account: CatalogAccount {
                name: "nico".to_owned(),
                reads_gated: true,
            },
        }
    }

    #[test]
    fn the_keychain_is_not_read_before_the_token_is_needed_then_only_once() {
        let store = FakeSecretStore::holding(saved("hf_one"));
        let keeper = TokenKeeper::new(store.clone());
        assert_eq!(store.reads(), 0);

        assert_eq!(keeper.token(), Ok(Some(token("hf_one"))));
        assert_eq!(keeper.token(), Ok(Some(token("hf_one"))));
        assert_eq!(keeper.saved(), Ok(Some(saved("hf_one"))));

        assert_eq!(store.reads(), 1);
    }

    #[test]
    fn a_keychain_without_a_token_is_not_read_again_either() {
        let store = FakeSecretStore::default();
        let keeper = TokenKeeper::new(store.clone());

        assert_eq!(keeper.token(), Ok(None));
        assert_eq!(keeper.token(), Ok(None));

        assert_eq!(store.reads(), 1);
    }

    #[test]
    fn a_token_saved_or_deleted_is_known_at_once() {
        let store = FakeSecretStore::default();
        let keeper = TokenKeeper::new(store.clone());
        assert_eq!(keeper.token(), Ok(None));

        keeper.save(saved("hf_one")).unwrap();
        assert_eq!(keeper.token(), Ok(Some(token("hf_one"))));
        keeper.delete().unwrap();
        assert_eq!(keeper.token(), Ok(None));

        assert_eq!(store.read(), Ok(None));
    }

    #[test]
    fn a_keychain_left_locked_is_asked_again_only_when_the_user_looks_at_their_account() {
        let store = FakeSecretStore::holding(saved("hf_one"));
        store.fail_with(Some(SecretStoreError::Locked));
        let keeper = TokenKeeper::new(store.clone());

        assert_eq!(keeper.token(), Err(SecretStoreError::Locked));
        assert_eq!(keeper.token(), Err(SecretStoreError::Locked));
        assert_eq!(store.reads(), 1);

        store.fail_with(None);
        assert_eq!(keeper.saved(), Ok(Some(saved("hf_one"))));
        assert_eq!(keeper.token(), Ok(Some(token("hf_one"))));
        assert_eq!(store.reads(), 2);
    }

    #[test]
    fn a_token_the_keychain_did_not_take_or_delete_changes_nothing() {
        let store = FakeSecretStore::holding(saved("hf_one"));
        let keeper = TokenKeeper::new(store.clone());
        assert_eq!(keeper.token(), Ok(Some(token("hf_one"))));
        store.fail_with(Some(SecretStoreError::Locked));

        assert_eq!(keeper.save(saved("hf_two")), Err(SecretStoreError::Locked));
        assert_eq!(keeper.delete(), Err(SecretStoreError::Locked));

        assert_eq!(keeper.token(), Ok(Some(token("hf_one"))));
    }
}
