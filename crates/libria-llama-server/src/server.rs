//! A running llama-server with its model: started, waited for, asked for
//! replies, and stopped when dropped.

use std::fmt;
use std::io;
use std::net::{Ipv4Addr, TcpListener};
use std::ops::ControlFlow;
use std::path::Path;
use std::process::{ExitStatus, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use libria_application::ports::InferenceError;
use libria_domain::{GenerationParams, Message};

use crate::client::{Answer, Client, is_timeout};
use crate::command::{self, ApiKey};
use crate::log::ServerLog;
use crate::reasoning::ReplyText;
use crate::request::chat_request;
use crate::sse::{ReplyEvent, error_in, next_event};
use crate::tied_child::TiedChild;
use crate::{LlamaServerSettings, ServerProgram};

/// How often a server that loads its model is asked whether it is ready.
const READY_POLL: Duration = Duration::from_millis(20);

/// How long a server that closed the connection has to turn out to have
/// ended: its connections close a moment before its process does.
const LAST_BREATH: Duration = Duration::from_secs(1);

/// What the server logs when it cannot apply a model's chat template. A
/// test with the real server keeps it in step with the pinned build.
const TEMPLATE_REFUSED: &str = "chat template parsing error";

/// The kind of the error for a conversation longer than the context.
const TOO_LONG: &str = "exceed_context_size_error";

pub(crate) struct Server {
    process: TiedChild,
    log: ServerLog,
    client: Client,
    settings: LlamaServerSettings,
}

impl fmt::Debug for Server {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Server")
            .field("process", &self.process)
            .finish_non_exhaustive()
    }
}

impl Server {
    /// Starts `program`, already checked, with the model at `model`, and
    /// waits until it can write replies.
    pub(crate) fn start(
        program: &ServerProgram,
        model: &Path,
        settings: LlamaServerSettings,
    ) -> Result<Self, InferenceError> {
        let key = ApiKey::random().map_err(|error| failure(&error))?;
        let port = free_port().map_err(|error| failure(&error))?;
        let mut command =
            command::serve(program, std::env::vars_os(), model, port, &key, &settings);
        let (output, server_output) = io::pipe().map_err(|error| failure(&error))?;
        let server_errors = server_output.try_clone().map_err(|e| failure(&e))?;
        command
            .stdin(Stdio::null())
            .stdout(server_output)
            .stderr(server_errors);
        let process = TiedChild::spawn(command).map_err(|error| failure(&error))?;
        let mut server = Self {
            process,
            log: ServerLog::follow(output).map_err(|error| failure(&error))?,
            client: Client::new(port, &key, settings.silence_timeout),
            settings,
        };
        server.wait_until_ready()?;
        Ok(server)
    }

    fn wait_until_ready(&mut self) -> Result<(), InferenceError> {
        let started = Instant::now();
        loop {
            // Asked before the process is looked at: were another program to
            // answer on the port, the server could not have opened it, and
            // would have ended.
            let ready = self.client.is_ready();
            if let Some(status) = self.process.status() {
                return Err(self.refusal(status));
            }
            if ready {
                return Ok(());
            }
            if started.elapsed() > self.settings.ready_timeout {
                return Err(self.timed_out("the model did not load"));
            }
            thread::sleep(READY_POLL);
        }
    }

    /// Has the model write the reply that follows `messages`.
    pub(crate) fn write_reply(
        &mut self,
        messages: &[Message],
        params: GenerationParams,
        on_chunk: &mut dyn FnMut(&str) -> ControlFlow<()>,
    ) -> Result<(), InferenceError> {
        if let Some(status) = self.process.status() {
            return Err(self.crash(status));
        }
        let request = chat_request(messages, params).map_err(|error| failure(&error))?;
        let mut reply = match self.client.ask(request) {
            Ok(Answer::Reply(reply)) => reply,
            Ok(Answer::Refusal(status, body)) => return Err(refused_request(status, &body)),
            Err(error) => return Err(self.lost(&error)),
        };
        let mut text = ReplyText::default();
        loop {
            let (reasoning, answer) = match next_event(&mut reply) {
                Ok(Some(ReplyEvent::Piece { reasoning, answer })) => (reasoning, answer),
                Ok(Some(ReplyEvent::Done)) => return Ok(()),
                Ok(Some(ReplyEvent::Failed(why))) => return Err(failure(&why)),
                Ok(None) => return Err(self.lost(&io::ErrorKind::UnexpectedEof.into())),
                Err(error) => return Err(self.lost(&error)),
            };
            let reasoning = (!reasoning.is_empty()).then(|| text.reasoning(&reasoning));
            let answer = (!answer.is_empty()).then(|| text.answer(&answer));
            for chunk in reasoning.iter().chain(&answer) {
                if on_chunk(chunk).is_break() {
                    // Dropping the reply closes the connection, on which the
                    // server stops writing after a token or two.
                    return Ok(());
                }
            }
        }
    }

    /// Why the server ended while it loaded its model. It exits with a
    /// status of its own when it refuses the file, and logs why.
    fn refusal(&self, status: ExitStatus) -> InferenceError {
        if is_crash(status) {
            return self.crash(status);
        }
        let last_lines = self.log.last_lines();
        if last_lines.contains(TEMPLATE_REFUSED) {
            return InferenceError::UnsupportedChatTemplate;
        }
        InferenceError::EngineFailure(format!("the server refused the model: {last_lines}"))
    }

    fn crash(&self, status: ExitStatus) -> InferenceError {
        InferenceError::EngineCrashed(format!("{status}: {}", self.log.last_lines()))
    }

    fn timed_out(&self, what: &str) -> InferenceError {
        InferenceError::EngineTimedOut(what.to_owned())
    }

    /// What became of a server that no longer answers: silent, gone, or
    /// there but done with this reply.
    fn lost(&mut self, error: &io::Error) -> InferenceError {
        if is_timeout(error) {
            return self.timed_out("the server stopped answering");
        }
        match self.process.status_within(LAST_BREATH) {
            Some(status) => self.crash(status),
            None => InferenceError::EngineFailure(format!("the reply was cut: {error}")),
        }
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let status = self.process.stop(self.settings.stop_timeout);
        tracing::debug!(?status, "llama-server stopped");
    }
}

/// Whether a program ended against its will: by a signal, or on Windows
/// with one of the system's own error codes, which are negative.
fn is_crash(status: ExitStatus) -> bool {
    status.code().is_none_or(|code| code < 0)
}

/// Why the server refused a request, with its HTTP status.
fn refused_request(status: u16, body: &str) -> InferenceError {
    let error = error_in(body).unwrap_or_default();
    if error.kind == TOO_LONG {
        return InferenceError::ContextTooLong;
    }
    InferenceError::EngineFailure(format!(
        "the server refused the request ({status}): {}",
        error.message
    ))
}

fn failure(error: &impl fmt::Display) -> InferenceError {
    InferenceError::EngineFailure(error.to_string())
}

/// A port of this machine that no program uses, which the system picks at
/// random. It is free again for a moment, until the server opens it: were
/// another program to take it, the server would end, and say why.
fn free_port() -> io::Result<u16> {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
    Ok(listener.local_addr()?.port())
}
