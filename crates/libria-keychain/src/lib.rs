//! LibrIA secrets: the adapter that implements the application's
//! `SecretStore` port on the operating system's keychain, the one place made
//! to keep them.
//!
//! No keyring type leaves this crate: every failure is reported as the
//! port's error, without the secret.

mod entry;
mod error;

use keyring::{Entry, Error};
use libria_application::ports::{SavedToken, SecretStore, SecretStoreError};

/// The token of the user's account on the catalogue, in one entry of the
/// system's keychain.
///
/// Making one opens nothing: the keychain is reached at the first call, which
/// may ask the user to unlock it. A system found without a keychain then is
/// taken to have none until the app starts again.
#[derive(Debug, Clone)]
pub struct KeychainStore {
    service: String,
}

impl KeychainStore {
    /// The name of the entry within its application's.
    const ACCOUNT: &str = "huggingface";

    /// The store whose entry is under the name `service`, which the system's
    /// own keychain manager shows: the application's.
    pub fn new(service: &str) -> Self {
        Self {
            service: service.to_owned(),
        }
    }

    fn entry(&self) -> Result<Entry, SecretStoreError> {
        Entry::new(&self.service, Self::ACCOUNT).map_err(|error| error::translate(&error))
    }
}

impl SecretStore for KeychainStore {
    fn read(&self) -> Result<Option<SavedToken>, SecretStoreError> {
        let text = match self.entry()?.get_password() {
            Ok(text) => text,
            Err(Error::NoEntry) => return Ok(None),
            Err(error) => return Err(error::translate(&error)),
        };
        let saved = entry::decode(&text);
        if saved.is_none() {
            // The user will be asked for a token, which will replace it.
            tracing::warn!("LibrIA's entry in the keychain could not be understood");
        }
        Ok(saved)
    }

    fn save(&self, saved: &SavedToken) -> Result<(), SecretStoreError> {
        let text = entry::encode(saved).ok_or_else(|| {
            SecretStoreError::Failure("the entry could not be written".to_owned())
        })?;
        self.entry()?
            .set_password(&text)
            .map_err(|error| error::translate(&error))
    }

    fn delete(&self) -> Result<(), SecretStoreError> {
        match self.entry()?.delete_credential() {
            Ok(()) | Err(Error::NoEntry) => Ok(()),
            Err(error) => Err(error::translate(&error)),
        }
    }
}
