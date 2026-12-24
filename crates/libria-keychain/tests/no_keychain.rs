//! A system without a keychain says so, and the token is kept nowhere: on
//! Linux, a session without the bus the Secret Service answers on.
#![cfg(target_os = "linux")]

use std::process::Command;

use libria_application::ports::{SavedToken, SecretStore, SecretStoreError};
use libria_domain::{AccessToken, CatalogAccount};
use libria_keychain::KeychainStore;

/// Set in the process that has no keychain.
const WITHOUT_KEYCHAIN: &str = "LIBRIA_TEST_WITHOUT_KEYCHAIN";

/// keyring looks for the keychain once per process, at an address a test
/// cannot change for itself: this one runs itself again in a process apart.
#[test]
fn a_system_without_a_keychain_says_so() {
    if std::env::var_os(WITHOUT_KEYCHAIN).is_some() {
        return every_call_says_there_is_no_keychain(AccessToken::new("hf_test").unwrap());
    }
    let output = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "a_system_without_a_keychain_says_so"])
        .env(WITHOUT_KEYCHAIN, "1")
        .env("DBUS_SESSION_BUS_ADDRESS", "unix:path=/nonexistent/bus")
        .output()
        .unwrap();

    let told = String::from_utf8_lossy(&output.stdout);
    assert!(output.status.success(), "{told}");
    assert!(told.contains("1 passed"), "{told}");
}

fn every_call_says_there_is_no_keychain(token: AccessToken) {
    let store = KeychainStore::new("LibrIA test without a keychain");
    let saved = SavedToken {
        token,
        account: CatalogAccount {
            name: "nico".to_owned(),
            reads_gated: true,
        },
    };

    for answer in [store.read().map(drop), store.save(&saved), store.delete()] {
        assert!(
            matches!(answer, Err(SecretStoreError::Unavailable(_))),
            "{answer:?}"
        );
    }
}
