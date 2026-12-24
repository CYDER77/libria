//! Translates keyring's errors into the port's, without the secret: two of
//! them carry the bytes of the entry that could not be read.

use keyring::{Entry, Error};
use libria_application::ports::SecretStoreError;

/// What `error` means for the port.
pub(crate) fn translate(error: &Error) -> SecretStoreError {
    match error {
        Error::NoDefaultStore => SecretStoreError::Unavailable(why_no_keychain()),
        // On Linux and macOS, the keychain stayed locked. Windows opens its
        // own with the session: here, there is no such session.
        Error::NoStorageAccess(cause) if cfg!(windows) => {
            SecretStoreError::Unavailable(cause.to_string())
        }
        Error::NoStorageAccess(_) => SecretStoreError::Locked,
        Error::BadEncoding(_) | Error::BadDataFormat(..) => {
            SecretStoreError::Failure("the entry could not be read".to_owned())
        }
        other => SecretStoreError::Failure(other.to_string()),
    }
}

/// Why the system's keychain could not be reached, which keyring keeps apart
/// from the error of the call.
fn why_no_keychain() -> String {
    match Entry::store_status() {
        Err(error) => error.to_string(),
        Ok(()) => "no reason was given".to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[cfg(not(windows))]
    fn a_keychain_the_user_did_not_unlock_is_locked() {
        let dismissed = Error::NoStorageAccess("prompt dismissed".into());

        assert_eq!(translate(&dismissed), SecretStoreError::Locked);
    }

    #[test]
    fn a_failure_keeps_the_system_s_words_for_the_log() {
        let failed = Error::PlatformFailure("the bus hung up".into());

        assert_eq!(
            translate(&failed),
            SecretStoreError::Failure("Platform failure: the bus hung up".to_owned())
        );
    }

    #[test]
    fn an_error_that_carries_the_secret_does_not_give_it() {
        let secret = b"hf_AbC123";
        for error in [
            Error::BadEncoding(secret.to_vec()),
            Error::BadDataFormat(secret.to_vec(), "hf_AbC123 is malformed".into()),
        ] {
            let translated = translate(&error);

            assert!(matches!(translated, SecretStoreError::Failure(_)));
            for text in [translated.to_string(), format!("{translated:?}")] {
                assert!(!text.contains("hf_AbC123"), "{text}");
                assert!(!text.contains("104, 102"), "{text}");
            }
        }
    }
}
