//! The contract of [`SecretStore`]: what any implementation must do,
//! wherever it keeps the token. Each function is one rule; it takes an empty
//! store and fails loudly when the rule is broken. Run them all with
//! [`secret_store_contract!`].
//!
//! [`secret_store_contract!`]: crate::secret_store_contract

// This module is test code that ships in the library, behind the
// `test-support` feature, so that other crates can run it. Clippy only
// treats `#[test]` functions as tests; here too, failing loudly is the point.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use libria_domain::{AccessToken, CatalogAccount};

use crate::ports::{SavedToken, SecretStore};

/// Writes one `#[test]` per rule of the [`SecretStore`] contract, each run on
/// an empty store made by `$new_store`: a function or closure that takes no
/// argument and gives a [`SecretStore`]. Invoke it in a test module of the
/// crate that implements the port, with the attributes every rule needs, such
/// as `#[ignore]` for the system's own keychain:
///
/// ```ignore
/// mod contract {
///     libria_application::secret_store_contract!(
///         MyKeychain::new,
///         rules: [#[ignore = "needs a keychain"]],
///     );
/// }
/// ```
// The rules are listed by name and each one calls the function of the same
// name in this module: every new rule must be added to this list.
#[macro_export]
macro_rules! secret_store_contract {
    ($new_store:expr) => {
        $crate::secret_store_contract!($new_store, rules: []);
    };
    ($new_store:expr, rules: [$(#[$meta:meta])*] $(,)?) => {
        $crate::secret_store_contract!(@rules $new_store; [$(#[$meta])*];
            a_new_store_holds_no_token,
            the_token_saved_comes_back_with_its_account,
            saving_a_token_replaces_the_one_before,
            a_token_deleted_is_gone,
            deleting_when_there_is_no_token_is_not_an_error,
            a_token_can_be_saved_after_one_was_deleted,
        );
    };
    // `$attributes` is taken as one token tree and opened in `@rule`, as in
    // `inference_engine_contract!`.
    (@rules $new_store:expr; $attributes:tt; $($rule:ident),+ $(,)?) => {
        $(
            $crate::secret_store_contract!(@rule $new_store; $attributes; $rule);
        )+
    };
    (@rule $new_store:expr; [$(#[$meta:meta])*]; $rule:ident) => {
        $(#[$meta])*
        #[test]
        fn $rule() {
            $crate::contract::secret_store::$rule(($new_store)());
        }
    };
}

/// A token of `text`, of an account named `name`.
fn saved(text: &str, name: &str, reads_gated: bool) -> SavedToken {
    SavedToken {
        token: AccessToken::new(text).unwrap(),
        account: CatalogAccount {
            name: name.to_owned(),
            reads_gated,
        },
    }
}

/// Nothing is kept before anything is saved.
pub fn a_new_store_holds_no_token(store: impl SecretStore) {
    assert_eq!(store.read(), Ok(None));
}

/// The token comes back whole, with all that is known of its account.
pub fn the_token_saved_comes_back_with_its_account(store: impl SecretStore) {
    let kept = saved("hf_contract_one", "Zoé \"Z\" Müller", false);

    store.save(&kept).unwrap();

    assert_eq!(store.read(), Ok(Some(kept)));
}

/// One token is kept: a new one takes the place of the one before.
pub fn saving_a_token_replaces_the_one_before(store: impl SecretStore) {
    store.save(&saved("hf_contract_one", "one", true)).unwrap();
    let second = saved("hf_contract_two", "two", true);

    store.save(&second).unwrap();

    assert_eq!(store.read(), Ok(Some(second)));
}

/// Nothing is left of a token deleted.
pub fn a_token_deleted_is_gone(store: impl SecretStore) {
    store.save(&saved("hf_contract_one", "one", true)).unwrap();

    store.delete().unwrap();

    assert_eq!(store.read(), Ok(None));
}

/// The user may ask to delete what is gone already.
pub fn deleting_when_there_is_no_token_is_not_an_error(store: impl SecretStore) {
    assert_eq!(store.delete(), Ok(()));
}

/// Deleting leaves the store ready for another token.
pub fn a_token_can_be_saved_after_one_was_deleted(store: impl SecretStore) {
    store.save(&saved("hf_contract_one", "one", true)).unwrap();
    store.delete().unwrap();
    let second = saved("hf_contract_two", "two", true);

    store.save(&second).unwrap();

    assert_eq!(store.read(), Ok(Some(second)));
}
