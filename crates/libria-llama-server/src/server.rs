//! A running llama-server with its model: started, waited for, asked for
//! replies, and stopped when dropped.

use std::fmt;
use std::io;
use std::net::{Ipv4Addr, TcpListener};
use std::path::{Path, PathBuf};
use std::process::{ExitStatus, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use libria_application::ports::{InferenceError, NextStep, OnChunk, StopReason, ThinkingControls};
use libria_domain::{ChatTemplate, GenerationParams, MaxTokens, Message, ReplyPart, Role};

use crate::capabilities::engine_name;
use crate::client::{Answer, Client, is_timeout};
use crate::command::{self, ApiKey};
use crate::log::{LastLines, ServerLog};
use crate::refusal::reason_in;
use crate::request::{Prompt, chat_request};
use crate::sse::{Piece, ReplyEvent, error_in, next_event};
use crate::template::{TemplateAbilities, context_size_in, reasoning_can_be_ended};
use crate::tied_child::TiedChild;
use crate::{LlamaServerSettings, ServerProgram};

/// How often a server that loads its model is asked whether it is ready.
const READY_POLL: Duration = Duration::from_millis(20);

/// How long a server that closed the connection has to turn out to have
/// ended: its connections close a moment before its process does.
const LAST_BREATH: Duration = Duration::from_secs(1);

/// The kind of the error for a conversation longer than the context.
const TOO_LONG: &str = "exceed_context_size_error";

pub(crate) struct Server {
    process: TiedChild,
    log: ServerLog,
    client: Client,
    settings: LlamaServerSettings,
    /// The size of the context window, in tokens: the one asked for, or
    /// what the model was trained for if it is less.
    context_size: u32,
    template: TemplateAbilities,
    /// Whether the reasoning can be ended before the model ends it.
    reasoning_can_be_ended: bool,
    /// The folders of the model and of the engine, which its log names.
    folders: [PathBuf; 2],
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
    /// Starts `program`, already checked, with the model at `model`, whose
    /// chat template is `template`, and waits until it can write replies.
    pub(crate) fn start(
        program: &ServerProgram,
        model: &Path,
        template: Option<&ChatTemplate>,
        settings: LlamaServerSettings,
    ) -> Result<Self, InferenceError> {
        let key = ApiKey::random().map_err(|error| failure(&error))?;
        let port = free_port().map_err(|error| failure(&error))?;
        let reasoning_can_be_ended = reasoning_can_be_ended(template);
        let mut command = command::serve(
            program,
            std::env::vars_os(),
            model,
            port,
            &key,
            &settings,
            reasoning_can_be_ended,
        );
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
            context_size: settings.context_size.get(),
            template: TemplateAbilities::default(),
            reasoning_can_be_ended,
            folders: [model, &program.executable].map(folder_of),
        };
        server.wait_until_ready()?;
        server.learn_about_the_model();
        Ok(server)
    }

    /// Asks the server, now ready, what LibrIA must know of its model to
    /// write to it. What it does not say keeps its first value: the model
    /// can chat all the same.
    fn learn_about_the_model(&mut self) {
        self.template = TemplateAbilities::of(&self.client);
        match self.client.properties() {
            Ok(properties) => {
                self.context_size = context_size_in(&properties).unwrap_or(self.context_size);
            }
            Err(error) => tracing::warn!("could not read the server's properties: {error}"),
        }
    }

    pub(crate) fn thinking_controls(&self) -> ThinkingControls {
        ThinkingControls {
            can_be_turned_off: self.template.obeys_thinking,
            can_be_ended: self.reasoning_can_be_ended,
        }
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

    /// Has the model write the reply that follows `messages`, or go on with
    /// the last one.
    pub(crate) fn write_reply(
        &mut self,
        messages: &[Message],
        params: GenerationParams,
        on_chunk: &mut OnChunk<'_>,
    ) -> Result<StopReason, InferenceError> {
        if let Some(status) = self.process.status() {
            return Err(self.crash(status));
        }
        let prompt = self.prompt(messages, params);
        let request = chat_request(prompt, params, self.reasoning_can_be_ended)
            .map_err(|error| failure(&error))?;
        let mut reply = match self.client.ask(request) {
            Ok(Answer::Reply(reply)) => reply,
            Ok(Answer::Refusal(status, body)) => return Err(refused_request(status, &body)),
            Err(error) => return Err(self.lost(&error)),
        };
        let mut end = StopReason::Finished;
        let mut may_end_reasoning = self.reasoning_can_be_ended;
        loop {
            let piece = match next_event(&mut reply) {
                Ok(Some(ReplyEvent::Piece(piece))) => piece,
                Ok(Some(ReplyEvent::Done)) => return Ok(end),
                Ok(Some(ReplyEvent::Failed(why))) => return Err(failure(&why)),
                Ok(None) => return Err(self.lost(&io::ErrorKind::UnexpectedEof.into())),
                Err(error) => return Err(self.lost(&error)),
            };
            match hand_over(&piece, on_chunk) {
                NextStep::GoOn => {}
                NextStep::EndReasoning if may_end_reasoning => {
                    // Asked once: the pieces already on their way may well
                    // bring the same answer.
                    may_end_reasoning = false;
                    self.end_reasoning(&piece.id);
                }
                NextStep::EndReasoning => {}
                // Dropping the reply closes the connection, on which the
                // server stops writing after a token or two.
                NextStep::Stop => return Ok(StopReason::Cancelled),
            }
            if let Some(tokens) = piece.cut_after {
                end = self.limit_met(tokens, params.max_tokens);
            }
        }
    }

    /// What the model reads. A template that gives it its earlier reasoning
    /// again gets it, as the model was trained with, unless the reply would
    /// then lack room: a few long reasonings fill the context window.
    fn prompt<'messages>(
        &self,
        messages: &'messages [Message],
        params: GenerationParams,
    ) -> Prompt<'messages> {
        let thinking = self.template.obeys_thinking.then_some(params.thinking);
        let answers_alone = Prompt::new(messages, false, thinking);
        if !self.template.rereads_reasoning || !holds_earlier_reasoning(messages) {
            return answers_alone;
        }
        let whole = Prompt::new(messages, true, thinking);
        match self.tokens_of(&whole) {
            Ok(tokens) if self.leaves_room(tokens, params.max_tokens) => whole,
            Ok(_) => answers_alone,
            Err(error) => {
                tracing::warn!("could not measure the conversation: {error}");
                answers_alone
            }
        }
    }

    fn tokens_of(&self, prompt: &Prompt<'_>) -> io::Result<usize> {
        self.client
            .count_tokens(&self.client.apply_template(prompt)?)
    }

    /// Whether a reply of `max_tokens` fits after a prompt of `tokens`.
    fn leaves_room(&self, tokens: usize, max_tokens: MaxTokens) -> bool {
        let tokens = u32::try_from(tokens).unwrap_or(u32::MAX);
        tokens.saturating_add(max_tokens.value()) <= self.context_size
    }

    /// Which limit ended a reply of `tokens`: when the length asked for was
    /// not reached, the context window was full.
    fn limit_met(&self, tokens: u32, max_tokens: MaxTokens) -> StopReason {
        if tokens < max_tokens.value() {
            StopReason::FullContext(self.context_size)
        } else {
            StopReason::MaxTokens
        }
    }

    /// Asks the server to end the reasoning of the reply `id`. A failure is
    /// only logged: the model goes on thinking, up to its budget.
    fn end_reasoning(&self, id: &str) {
        if let Err(error) = self.client.end_reasoning(id) {
            tracing::warn!("could not end the model's reasoning: {error}");
        }
    }

    /// Why the server ended while it loaded its model. It exits with a
    /// status of its own when it refuses the file, and logs why.
    fn refusal(&self, status: ExitStatus) -> InferenceError {
        let last_lines = self.log.last_lines();
        let details = self.details(&status.to_string(), &last_lines);
        match reason_in(&last_lines.errors) {
            Some(reason) => InferenceError::Unusable {
                reason,
                details: Some(details),
            },
            None if is_crash(status) => InferenceError::EngineCrashed(details),
            None => InferenceError::EngineFailure(details),
        }
    }

    fn crash(&self, status: ExitStatus) -> InferenceError {
        InferenceError::EngineCrashed(self.details(&status.to_string(), &self.log.last_lines()))
    }

    fn timed_out(&self, what: &str) -> InferenceError {
        // The server still runs: its log has not ended.
        InferenceError::EngineTimedOut(self.details(what, &self.log.lines_so_far()))
    }

    /// What a bug report needs: the engine, what happened to it, and its
    /// last lines, without the user's folders, whose names tell who they
    /// are, nor anything but text.
    fn details(&self, what: &str, last_lines: &LastLines) -> String {
        let mut said = last_lines.all.clone();
        for folder in self.folders.iter().filter(|f| f.file_name().is_some()) {
            let folder = format!("{}{}", folder.display(), std::path::MAIN_SEPARATOR);
            said = said.replace(&folder, "");
        }
        said.retain(|character| character == '\n' || !character.is_control());
        format!("{}, {what}\n{said}", engine_name())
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

/// Hands over the two texts of `piece`, those that are not empty, and
/// returns what to do next.
fn hand_over(piece: &Piece, on_chunk: &mut OnChunk<'_>) -> NextStep {
    let mut next = NextStep::GoOn;
    for (part, text) in [
        (ReplyPart::Reasoning, &piece.reasoning),
        (ReplyPart::Answer, &piece.answer),
    ] {
        if !text.is_empty() {
            next = on_chunk(part, text);
        }
        if next == NextStep::Stop {
            break;
        }
    }
    next
}

/// Whether a reply before the last message came with its reasoning. That of
/// the last one, which the model goes on with, is always sent.
fn holds_earlier_reasoning(messages: &[Message]) -> bool {
    let Some((_, earlier)) = messages.split_last() else {
        return false;
    };
    earlier
        .iter()
        .any(|message| message.role() == Role::Assistant && message.reasoning().is_some())
}

fn folder_of(file: &Path) -> PathBuf {
    file.parent().unwrap_or(Path::new("")).to_owned()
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
