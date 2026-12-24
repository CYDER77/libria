use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use crate::ports::{SavedToken, SecretStore, SecretStoreError};

/// A keychain kept in memory, so use cases can be tested without the
/// system's. It can be told to fail, and counts how often it was read: a
/// real one may ask the user for a password each time.
///
/// Clones share one keychain, as every program of a user's session does.
#[derive(Debug, Clone, Default)]
pub struct FakeSecretStore {
    state: Arc<Mutex<State>>,
}

#[derive(Debug, Default)]
struct State {
    saved: Option<SavedToken>,
    failure: Option<SecretStoreError>,
    reads: usize,
}

impl FakeSecretStore {
    /// A keychain where `saved` is kept already.
    pub fn holding(saved: SavedToken) -> Self {
        let store = Self::default();
        store.lock().saved = Some(saved);
        store
    }

    /// A keychain that fails every call with `error`.
    pub fn failing(error: SecretStoreError) -> Self {
        let store = Self::default();
        store.fail_with(Some(error));
        store
    }

    /// Fails every call from now on with `error`, or none with `None`.
    pub fn fail_with(&self, error: Option<SecretStoreError>) {
        self.lock().failure = error;
    }

    /// How many times it was read, failures included.
    pub fn reads(&self) -> usize {
        self.lock().reads
    }

    /// The shared state. A test that panicked while holding it leaves it as
    /// it was, which is still worth reading.
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl State {
    fn check_works(&self) -> Result<(), SecretStoreError> {
        match &self.failure {
            Some(error) => Err(error.clone()),
            None => Ok(()),
        }
    }
}

impl SecretStore for FakeSecretStore {
    fn read(&self) -> Result<Option<SavedToken>, SecretStoreError> {
        let mut state = self.lock();
        state.reads += 1;
        state.check_works()?;
        Ok(state.saved.clone())
    }

    fn save(&self, saved: &SavedToken) -> Result<(), SecretStoreError> {
        let mut state = self.lock();
        state.check_works()?;
        state.saved = Some(saved.clone());
        Ok(())
    }

    fn delete(&self) -> Result<(), SecretStoreError> {
        let mut state = self.lock();
        state.check_works()?;
        state.saved = None;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    // The rules every keychain follows, the system's included.
    mod contract {
        crate::secret_store_contract!(crate::fakes::FakeSecretStore::default);
    }
}
