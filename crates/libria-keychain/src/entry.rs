//! What the keychain entry holds: a JSON text, since KWallet takes only
//! text, with the token and what the catalogue said of its account.

use libria_application::ports::SavedToken;
use libria_domain::{AccessToken, CatalogAccount};
use serde::{Deserialize, Serialize};

/// The entry's content. It has no `Debug`, as it holds the secret.
#[derive(Serialize, Deserialize)]
struct Content {
    token: String,
    account: String,
    reads_gated: bool,
}

/// The text that keeps `saved`, or `None` when it cannot be written, which
/// no text of these fields leads to.
pub(crate) fn encode(saved: &SavedToken) -> Option<String> {
    let content = Content {
        token: saved.token.expose().to_owned(),
        account: saved.account.name.clone(),
        reads_gated: saved.account.reads_gated,
    };
    serde_json::to_string(&content).ok()
}

/// What `text` keeps, or `None` when it is not such an entry: made by
/// another program, or by a later version of LibrIA. Why is not told, as
/// serde's message may repeat the secret.
pub(crate) fn decode(text: &str) -> Option<SavedToken> {
    let content: Content = serde_json::from_str(text).ok()?;
    Some(SavedToken {
        token: AccessToken::new(&content.token).ok()?,
        account: CatalogAccount {
            name: content.account,
            reads_gated: content.reads_gated,
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn saved() -> SavedToken {
        SavedToken {
            token: AccessToken::new("hf_AbC123").unwrap(),
            account: CatalogAccount {
                name: "nico".to_owned(),
                reads_gated: false,
            },
        }
    }

    /// The entries kept on users' machines read like this one: a change of
    /// form must still read it.
    #[test]
    fn an_entry_is_a_json_text_with_the_token_and_its_account() {
        let text = r#"{"token":"hf_AbC123","account":"nico","reads_gated":false}"#;

        assert_eq!(encode(&saved()).as_deref(), Some(text));
        assert_eq!(decode(text), Some(saved()));
    }

    #[test]
    fn an_entry_that_is_not_one_of_ours_gives_nothing() {
        for text in [
            "",
            "hf_AbC123",
            r#"{"token":"hf_AbC123"}"#,
            r#"{"token":"two words","account":"nico","reads_gated":true}"#,
        ] {
            assert_eq!(decode(text), None, "{text}");
        }
    }
}
