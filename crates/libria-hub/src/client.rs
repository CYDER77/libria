use std::sync::Arc;
use std::time::Duration;

use hf_hub::{HFClient, HFClientBuilder, HFError};
use libria_domain::{AccessRefusal, AccessToken};
use reqwest::header::{RANGE, RETRY_AFTER};

use crate::failure::{Asked, Failure, describe};
use crate::runtime::AsyncRuntime;

/// How to reach the hub. `HubOptions::default()` reaches huggingface.co.
///
/// The timeouts and retries apply to the requests this crate and `hf-hub`
/// make. Files stored on Hugging Face's Xet service, most model files,
/// are fetched by `hf-xet` with an HTTP client of its own, which keeps its
/// defaults (60 seconds to connect, 300 seconds of silence): `hf-hub`
/// gives it no settings.
///
/// The fields are public because it is plain data: no rule links them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HubOptions {
    /// The hub's address, such as `https://huggingface.co`. Tests point it
    /// at a fake hub on their own machine.
    pub endpoint: String,
    /// How long to wait for the hub to accept a connection.
    pub connect_timeout: Duration,
    /// How long to wait for the hub to send anything, an answer or the
    /// next bytes of a file, before giving up. Not a limit on a whole
    /// download, which can rightly take hours.
    pub read_timeout: Duration,
    /// How many more times a request is tried when it fails for a reason
    /// that may pass (no connection, a timeout, a server error, too many
    /// requests), waiting longer each time. The listing of a repository's
    /// files is not retried.
    pub retries: usize,
}

impl Default for HubOptions {
    /// Hugging Face's hub, 10 seconds to connect, 30 seconds of silence at
    /// most, and 3 retries.
    fn default() -> Self {
        Self {
            endpoint: "https://huggingface.co".to_owned(),
            connect_timeout: Duration::from_secs(10),
            read_timeout: Duration::from_secs(30),
            retries: 3,
        }
    }
}

/// A connection to the hub, shared by the catalogue and the downloader:
/// one runtime and one pool of connections for both. Cloning it is cheap
/// and gives another handle on the same connection.
#[derive(Clone)]
pub struct HubClient {
    inner: Arc<Inner>,
    /// Gives the token of the user's account, if they gave one.
    token: Arc<TokenSource>,
}

/// Where a client finds the token of the user's account.
type TokenSource = dyn Fn() -> Option<AccessToken> + Send + Sync;

struct Inner {
    // Declared first so that it is dropped first: nothing may still use
    // the runtime once it shuts down.
    hub: HFClient,
    http: reqwest::Client,
    endpoint: String,
    retries: usize,
    runtime: AsyncRuntime,
}

/// Why a [`HubClient`] could not be set up.
///
/// The `#[error]` texts are for logs and developers only.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum HubError {
    /// The runtime or the HTTP client could not start, or the endpoint is
    /// not a valid address. The text comes from the underlying library.
    #[error("the hub client could not be set up: {0}")]
    Setup(String),
}

/// What the client says it is in every request.
const USER_AGENT: &str = concat!("libria/", env!("CARGO_PKG_VERSION"));

impl HubClient {
    /// A client that reaches the hub as `options` say. Nothing is sent
    /// yet: the first request goes out with the first call to a port.
    pub fn new(options: &HubOptions) -> Result<Self, HubError> {
        let setup = |error: &dyn std::error::Error| HubError::Setup(error.to_string());
        let http = reqwest::Client::builder()
            .user_agent(USER_AGENT)
            .connect_timeout(options.connect_timeout)
            .read_timeout(options.read_timeout)
            .build()
            .map_err(|error| setup(&error))?;
        let endpoint = options.endpoint.trim_end_matches('/').to_owned();
        let hub = hf_client(&http, &endpoint, options.retries)
            .build()
            .map_err(|error| setup(&error))?;
        let runtime = AsyncRuntime::start().map_err(|error| setup(&error))?;
        Ok(Self {
            inner: Arc::new(Inner {
                hub,
                http,
                endpoint,
                retries: options.retries,
                runtime,
            }),
            token: Arc::new(|| None),
        })
    }

    /// The same client, which finds the token of the user's account with
    /// `token`. It is asked for only once the hub says that a repository is
    /// gated, as the keychain may then ask the user for a password; and it is
    /// sent to the hub for that repository only. Without it, or when it gives
    /// `None`, every request is anonymous.
    pub fn with_token(
        self,
        token: impl Fn() -> Option<AccessToken> + Send + Sync + 'static,
    ) -> Self {
        Self {
            token: Arc::new(token),
            ..self
        }
    }

    /// The token of the user's account, if they gave one. May wait for the
    /// user to unlock the keychain: not to be called from async code.
    pub(crate) fn token(&self) -> Option<AccessToken> {
        (self.token)()
    }

    /// Runs the requests `ask` makes without a token; and when the hub
    /// answers that they need one, once more with the user's, if they gave
    /// one.
    pub(crate) fn ask<T, F>(&self, ask: impl Fn(Option<AccessToken>) -> F) -> Result<T, Failure>
    where
        F: Future<Output = Result<T, Failure>>,
    {
        let answer = self.block_on(ask(None));
        if answer.as_ref().err() != Some(&Failure::Refused(AccessRefusal::NoToken)) {
            return answer;
        }
        match self.token() {
            Some(token) => self.block_on(ask(Some(token))),
            None => answer,
        }
    }

    /// Asks for `url`, or for the bytes `range` of it, and gives the answer
    /// when it is a success. A `token` is sent only to the hub itself.
    pub(crate) async fn get(
        &self,
        url: &reqwest::Url,
        range: Option<&str>,
        token: Option<&AccessToken>,
    ) -> Result<reqwest::Response, Failure> {
        let mut request = self.inner.http.get(url.clone());
        if let Some(range) = range {
            request = request.header(RANGE, range);
        }
        let mut asked = Asked::Anonymously;
        if let Some(token) = token.filter(|_| self.is_the_hub_s(url)) {
            // Marked as a secret, which the HTTP client keeps out of its log.
            request = request.bearer_auth(token.expose());
            asked = Asked::WithToken;
        }
        let response = request
            .send()
            .await
            .map_err(|error| Failure::from_http(&error))?;
        if response.status().is_success() {
            Ok(response)
        } else {
            Err(failure_of(response, asked).await)
        }
    }

    /// Whether `url` is an address of the hub.
    fn is_the_hub_s(&self, url: &reqwest::Url) -> bool {
        reqwest::Url::parse(&self.inner.endpoint).is_ok_and(|hub| hub.origin() == url.origin())
    }

    /// The `hf-hub` client, which sends no token.
    pub(crate) fn hub(&self) -> &HFClient {
        &self.inner.hub
    }

    /// Another, on the same connections, which sends `token` to the hub with
    /// every request, for the files of a gated repository.
    pub(crate) fn hub_with(&self, token: &AccessToken) -> Result<HFClient, HFError> {
        hf_client(&self.inner.http, &self.inner.endpoint, self.inner.retries)
            .token(token.expose())
            .build()
    }

    /// The hub's address, without a trailing slash.
    pub(crate) fn endpoint(&self) -> &str {
        &self.inner.endpoint
    }

    /// Runs `future` on the client's runtime and waits for its output.
    pub(crate) fn block_on<F: std::future::Future>(&self, future: F) -> F::Output {
        self.inner.runtime.block_on(future)
    }
}

/// The settings of an `hf-hub` client that reaches `endpoint` through `http`.
fn hf_client(http: &reqwest::Client, endpoint: &str, retries: usize) -> HFClientBuilder {
    HFClient::builder()
        .endpoint(endpoint)
        .client(http.clone())
        // Downloads go to LibrIA's models folder, never to the shared
        // Hugging Face cache.
        .cache_enabled(false)
        .retry_max_attempts(retries)
}

/// What went wrong, from an answer to a request `asked` so that is not a
/// success.
async fn failure_of(response: reqwest::Response, asked: Asked) -> Failure {
    let status = response.status().as_u16();
    let headers = response.headers();
    let error_code = headers
        .get("x-error-code")
        .and_then(|value| value.to_str().ok())
        .map(str::to_owned);
    let retry_after = headers
        .get(RETRY_AFTER)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.trim().parse().ok())
        .map(Duration::from_secs);
    let message = response
        .text()
        .await
        .unwrap_or_else(|error| describe(&error));
    Failure::from_status(status, error_code.as_deref(), retry_after, message, asked)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_endpoint_that_is_not_an_address_is_refused() {
        let options = HubOptions {
            endpoint: "not an address".to_owned(),
            ..HubOptions::default()
        };

        assert!(matches!(HubClient::new(&options), Err(HubError::Setup(_))));
    }
}
