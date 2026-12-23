//! Talks to the server over HTTP, on this machine.

use std::io::{self, BufReader};
use std::time::Duration;

use serde::de::{DeserializeOwned, IgnoredAny};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use ureq::http::Response;
use ureq::{Agent, Body, BodyReader, RequestBuilder};

use crate::command::ApiKey;

/// How long the server has to say whether it is ready.
const HEALTH_TIMEOUT: Duration = Duration::from_secs(2);

/// How long the server has to answer a request that writes no reply. It
/// may be asked during a reply, which waits meanwhile.
const QUESTION_TIMEOUT: Duration = Duration::from_secs(5);

/// Sends the requests of one server.
pub(crate) struct Client {
    agent: Agent,
    address: String,
    authorization: String,
}

/// What the server answers to a request for a reply.
pub(crate) enum Answer {
    /// The reply, as it is written. Dropping it closes the connection, on
    /// which the server stops writing.
    Reply(BufReader<BodyReader<'static>>),
    /// A refusal: its HTTP status and what it says.
    Refusal(u16, String),
}

impl Client {
    /// A client of the server on `port` that `key` opens, which gives up
    /// after `silence_timeout` without a byte from it.
    pub(crate) fn new(port: u16, key: &ApiKey, silence_timeout: Duration) -> Self {
        let config = Agent::config_builder()
            // The user's proxy, which the environment names, must never be
            // sent a conversation.
            .proxy(None)
            .max_redirects(0)
            .http_status_as_error(false)
            // A connection kept from the last reply may be closed by now.
            .max_idle_connections(0)
            .timeout_per_write(Some(silence_timeout))
            .timeout_per_read(Some(silence_timeout))
            .build();
        Self {
            agent: Agent::new_with_config(config),
            address: format!("http://127.0.0.1:{port}"),
            authorization: key.authorization(),
        }
    }

    /// Whether the server has loaded its model and answers. It opens its
    /// port, and says that it is not ready, before that.
    pub(crate) fn is_ready(&self) -> bool {
        let health = self
            .agent
            .get(format!("{}/health", self.address))
            .config()
            .timeout_global(Some(HEALTH_TIMEOUT))
            .build()
            .call();
        health.is_ok_and(|answer| answer.status() == 200)
    }

    /// Asks for a reply, with the JSON `body`.
    pub(crate) fn ask(&self, body: String) -> io::Result<Answer> {
        let answer = self
            .post("/v1/chat/completions")
            .header("Content-Type", "application/json")
            .send(body)
            .map_err(ureq::Error::into_io)?;
        let status = answer.status().as_u16();
        let mut body: Body = answer.into_body();
        if status == 200 {
            return Ok(Answer::Reply(BufReader::new(body.into_reader())));
        }
        let text = body.read_to_string().map_err(ureq::Error::into_io)?;
        Ok(Answer::Refusal(status, text))
    }

    /// Has the model stop thinking and answer, in the reply `id`.
    pub(crate) fn end_reasoning(&self, id: &str) -> io::Result<()> {
        #[derive(Deserialize)]
        struct Outcome {
            success: bool,
            #[serde(default)]
            message: String,
        }
        let request = json!({ "id": id, "action": "reasoning_end" });
        let outcome: Outcome = self.question("/v1/chat/completions/control", &request)?;
        if outcome.success {
            Ok(())
        } else {
            Err(io::Error::other(outcome.message))
        }
    }

    /// What the model reads for a request's `messages`, laid out by its
    /// chat template.
    pub(crate) fn apply_template(&self, request: &impl Serialize) -> io::Result<String> {
        #[derive(Deserialize)]
        struct Applied {
            prompt: String,
        }
        let applied: Applied = self.question("/apply-template", request)?;
        Ok(applied.prompt)
    }

    /// How many tokens `prompt` makes, its special ones included.
    pub(crate) fn count_tokens(&self, prompt: &str) -> io::Result<usize> {
        #[derive(Deserialize)]
        struct Tokenized {
            tokens: Vec<IgnoredAny>,
        }
        let request = json!({ "content": prompt, "parse_special": true });
        let tokenized: Tokenized = self.question("/tokenize", &request)?;
        Ok(tokenized.tokens.len())
    }

    /// What the server says of itself and of its model.
    pub(crate) fn properties(&self) -> io::Result<Value> {
        let answer = self
            .agent
            .get(format!("{}/props", self.address))
            .header("Authorization", &self.authorization)
            .config()
            .timeout_global(Some(QUESTION_TIMEOUT))
            .build()
            .call()
            .map_err(ureq::Error::into_io)?;
        json_in(answer)
    }

    /// Asks something that is answered at once.
    fn question<T: DeserializeOwned>(&self, path: &str, request: &impl Serialize) -> io::Result<T> {
        let answer = self
            .post(path)
            .config()
            .timeout_global(Some(QUESTION_TIMEOUT))
            .build()
            .header("Content-Type", "application/json")
            .send(serde_json::to_string(request)?)
            .map_err(ureq::Error::into_io)?;
        json_in(answer)
    }

    fn post(&self, path: &str) -> RequestBuilder<ureq::typestate::WithBody> {
        self.agent
            .post(format!("{}{path}", self.address))
            .header("Authorization", &self.authorization)
    }
}

/// The JSON of an answer that is one, and a success.
fn json_in<T: DeserializeOwned>(answer: Response<Body>) -> io::Result<T> {
    let status = answer.status();
    let text = answer
        .into_body()
        .read_to_string()
        .map_err(ureq::Error::into_io)?;
    if status != 200 {
        return Err(io::Error::other(format!("{status}: {text}")));
    }
    Ok(serde_json::from_str(&text)?)
}

/// Whether `error` means that the server stayed silent too long.
pub(crate) fn is_timeout(error: &io::Error) -> bool {
    let inner = error.get_ref();
    let http = inner.and_then(|inner| inner.downcast_ref::<ureq::Error>());
    matches!(http, Some(ureq::Error::Timeout(_)))
}

#[cfg(test)]
mod tests {
    use std::net::TcpListener;
    use std::sync::mpsc;
    use std::thread;

    use super::*;

    #[test]
    fn a_server_that_does_not_read_the_request_is_given_up_on() {
        // The system accepts the connection for this program, which never
        // reads what comes: the request, a long conversation, fills what the
        // system keeps for it, then waits.
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let key = ApiKey::random().unwrap();
        let (sender, outcome) = mpsc::channel();
        thread::spawn(move || {
            let client = Client::new(port, &key, Duration::from_millis(200));
            let answer = client.ask("x".repeat(64 << 20));
            let _ = sender.send(answer.err().is_some_and(|error| is_timeout(&error)));
        });

        let timed_out = outcome.recv_timeout(Duration::from_secs(5));

        assert_eq!(timed_out, Ok(true));
    }
}
