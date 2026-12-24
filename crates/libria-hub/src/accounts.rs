use libria_application::ports::{CatalogAccounts, CatalogError};
use libria_domain::{AccessRefusal, AccessToken, CatalogAccount};
use serde::Deserialize;

use crate::catalog::hub_url;
use crate::client::HubClient;
use crate::failure::Failure;

/// The accounts of the Hugging Face hub: whose a token is, and the pages
/// where the user makes and revokes theirs.
pub struct HubAccounts {
    client: HubClient,
}

impl HubAccounts {
    /// The accounts of the hub `client` reaches.
    pub fn new(client: HubClient) -> Self {
        Self { client }
    }

    /// The address of the page where the user makes a token, set to one that
    /// can only read, which is enough.
    pub fn new_token_url(&self) -> String {
        format!(
            "{}/new?tokenType=read&displayName=LibrIA",
            self.tokens_url()
        )
    }

    /// The address of the page that lists the user's tokens, where they revoke
    /// one or change what it may do.
    pub fn tokens_url(&self) -> String {
        format!("{}/settings/tokens", self.client.endpoint())
    }

    async fn fetch_account(&self, token: &AccessToken) -> Result<WhoAmI, Failure> {
        let url = hub_url(self.client.endpoint(), &["api", "whoami-v2"])?;
        let response = self.client.get(&url, None, Some(token)).await?;
        // The body is not told when it cannot be read: it holds the user's
        // email address.
        response
            .json()
            .await
            .map_err(|_| Failure::Hub("the account could not be read".to_owned()))
    }
}

impl CatalogAccounts for HubAccounts {
    fn account_of(&self, token: &AccessToken) -> Result<Option<CatalogAccount>, CatalogError> {
        match self.client.block_on(self.fetch_account(token)) {
            Ok(told) => Ok(Some(told.account())),
            Err(Failure::Refused(AccessRefusal::TokenRefused)) => Ok(None),
            Err(failure) => Err(failure.into()),
        }
    }
}

/// What LibrIA reads of the hub's answer to "who am I?" (`whoami-v2`). It
/// tells much more of the user: their email address, their organizations.
#[derive(Deserialize)]
struct WhoAmI {
    name: String,
    auth: Option<Auth>,
}

#[derive(Deserialize)]
struct Auth {
    #[serde(rename = "accessToken")]
    access_token: Option<TokenDetails>,
}

/// What the token may do.
#[derive(Deserialize)]
struct TokenDetails {
    /// "read", "write" or "fineGrained", whose permissions were chosen one by
    /// one.
    role: Option<String>,
    #[serde(rename = "fineGrained")]
    fine_grained: Option<Permissions>,
}

#[derive(Deserialize)]
struct Permissions {
    #[serde(rename = "canReadGatedRepos")]
    can_read_gated_repos: Option<bool>,
}

impl WhoAmI {
    fn account(self) -> CatalogAccount {
        let token = self.auth.and_then(|auth| auth.access_token);
        CatalogAccount {
            name: self.name,
            reads_gated: token.is_none_or(|token| token.reads_gated()),
        }
    }
}

impl TokenDetails {
    /// Whether it may read the gated repositories its account was let into:
    /// every token may, but one whose permissions were chosen without it.
    fn reads_gated(&self) -> bool {
        self.role.as_deref() != Some("fineGrained")
            || self
                .fine_grained
                .as_ref()
                .and_then(|permissions| permissions.can_read_gated_repos)
                .unwrap_or(false)
    }
}
