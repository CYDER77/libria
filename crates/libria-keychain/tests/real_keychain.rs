//! The contract of `SecretStore`, and what only a real keychain shows, on
//! the system's own: `just test-keychain`. Every test has an entry of its
//! own, which it deletes: the user's is never touched.

use std::io::{self, Write};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use libria_application::ports::{SavedToken, SecretStore, SecretStoreError};
use libria_domain::{AccessToken, CatalogAccount};
use libria_keychain::KeychainStore;

/// An entry for one test, deleted when it ends, even by a failure.
struct TestKeychain {
    store: KeychainStore,
}

impl TestKeychain {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let number = NEXT.fetch_add(1, Ordering::Relaxed);
        let service = format!("LibrIA test {}-{number}", std::process::id());
        Self {
            store: KeychainStore::new(&service),
        }
    }
}

impl Drop for TestKeychain {
    fn drop(&mut self) {
        let _ = self.store.delete();
    }
}

impl SecretStore for TestKeychain {
    fn read(&self) -> Result<Option<SavedToken>, SecretStoreError> {
        self.store.read()
    }

    fn save(&self, saved: &SavedToken) -> Result<(), SecretStoreError> {
        self.store.save(saved)
    }

    fn delete(&self) -> Result<(), SecretStoreError> {
        self.store.delete()
    }
}

mod contract {
    libria_application::secret_store_contract!(
        crate::TestKeychain::new,
        rules: [#[ignore = "needs the system's keychain: `just test-keychain`"]],
    );
}

/// A log kept in memory.
#[derive(Clone, Default)]
struct Log(Arc<Mutex<Vec<u8>>>);

impl Write for Log {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let mut log = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        log.extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[test]
#[ignore = "needs the system's keychain: `just test-keychain`"]
fn the_token_stays_out_of_the_log_at_its_most_talkative() {
    let log = Log::default();
    let written = log.clone();
    // For every thread: the library may work on one of its own.
    tracing_subscriber::fmt()
        .with_max_level(tracing::Level::TRACE)
        .with_writer(move || written.clone())
        .init();
    let store = TestKeychain::new();
    let kept = SavedToken {
        token: AccessToken::new("hf_SecretOfTheTest").unwrap(),
        account: CatalogAccount {
            name: "nico".to_owned(),
            reads_gated: true,
        },
    };

    store.save(&kept).unwrap();
    assert_eq!(store.read(), Ok(Some(kept)));
    store.delete().unwrap();

    let log = String::from_utf8_lossy(&log.0.lock().unwrap()).into_owned();
    assert!(
        !log.is_empty(),
        "nothing was logged: the test proves nothing"
    );
    assert!(!log.contains("SecretOfTheTest"));
    // As a list of bytes, "Secret".
    assert!(!log.contains("83, 101, 99, 114, 101, 116"));
}
