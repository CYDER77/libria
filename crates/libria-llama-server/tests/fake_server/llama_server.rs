//! Plays llama-server for the tests, without a model: the same arguments,
//! environment, HTTP answers, log and exit statuses as build b13368, as far
//! as LibrIA relies on them.
//!
//! Without a script it is a tiny model that follows the engine contract: it
//! answers one question about Paris, counts when it is asked to, writes an
//! endless story to anything else, and counts words as tokens. A script, a JSON file named after the
//! model's with `.script.json` added, tells it how to misbehave ([`Script`]).
//! It writes what it was given and what happened to it in a journal, one
//! JSON value per line, named likewise with `.journal` added.

// This program is test code: failing loudly is the point.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::collections::BTreeMap;
use std::fs::{self, File, OpenOptions};
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use std::{env, process, thread};

use serde::Deserialize;
use serde_json::{Value, json};

/// How this server behaves.
#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
struct Script {
    /// What happens while the model loads, once the port is open.
    loading: Vec<Step>,
    /// What happens in place of the tiny model's reply.
    reply: Option<Vec<Step>>,
    /// Not to stop when asked to, but only when killed.
    ignores_stop: bool,
    /// The chat template gives the model the reasoning of earlier replies.
    rereads_reasoning: bool,
    /// The chat template reads `enable_thinking`.
    obeys_thinking: bool,
    /// The levels of reasoning effort the server finds in the chat template.
    effort_levels: Vec<String>,
    /// The server refuses to apply the chat template.
    refuses_apply_template: bool,
    /// The window it chooses when that is left to it (`--ctx-size 0`):
    /// what the model was trained for, shortened to what fits. Never under
    /// `--fit-ctx`.
    fitting_context: usize,
    /// What happens after `loading` when the window is left to it.
    loading_fitted: Vec<Step>,
    /// The sampling settings it uses when a request has none, as `/props`
    /// names them; its own usual values otherwise.
    sampling: Option<Value>,
}

/// One thing that happens.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Step {
    /// Writes a line in the log.
    Log(String),
    /// Does nothing for some milliseconds.
    WaitMs(u64),
    /// Ends the process with an exit status, as for a file it refuses.
    Exit(i32),
    /// Ends the process abruptly, as a segmentation fault would.
    Crash,
    /// Never does anything again.
    Hang,
    /// Sends an event of the reply.
    Event(Value),
    /// Goes on once it is asked to end its reasoning.
    WaitForReasoningEnd,
    /// Sends the comment that says the server is alive.
    SignOfLife,
    /// Answers with an HTTP status and a body instead of a reply.
    Refuse(u16, Value),
}

/// What every connection needs to know.
struct Server {
    key: String,
    context_size: usize,
    /// Whether the window was left to it.
    fitted: bool,
    script: Script,
    journal: PathBuf,
    ready: AtomicBool,
    reasoning_ended: AtomicBool,
}

fn main() {
    let arguments: Vec<String> = env::args().skip(1).collect();
    if let Some(template) = value_of(&arguments, "--chat-template-file") {
        judge_template(Path::new(template));
    }
    if arguments
        .iter()
        .any(|argument| argument == "--list-devices")
    {
        list_devices();
    }
    let model = value_of(&arguments, "--model").expect("a model");
    let script: Script = fs::read(format!("{model}.script.json"))
        .map(|bytes| serde_json::from_slice(&bytes).unwrap())
        .unwrap_or_default();
    if script.ignores_stop {
        ignore_stop();
    }
    let asked: usize = value_of(&arguments, "--ctx-size").unwrap().parse().unwrap();
    let context_size = if asked == 0 {
        assert_eq!(value_of(&arguments, "--fit"), Some("on"));
        let margins = value_of(&arguments, "--fit-target").expect("a margin");
        let mut margins = margins.split(',').map(str::parse::<u64>);
        assert!(margins.all(|margin| margin.is_ok()));
        let shortest = value_of(&arguments, "--fit-ctx").expect("a shortest window");
        script.fitting_context.max(shortest.parse().unwrap())
    } else {
        asked
    };
    let host = value_of(&arguments, "--host").expect("a host");
    let port: u16 = value_of(&arguments, "--port").unwrap().parse().unwrap();
    let server = Arc::new(Server {
        key: env::var("LLAMA_API_KEY").expect("a key"),
        context_size,
        fitted: asked == 0,
        journal: PathBuf::from(format!("{model}.journal")),
        ready: AtomicBool::new(false),
        reasoning_ended: AtomicBool::new(false),
        script,
    });
    server.note(&json!({
        "started": { "pid": process::id(), "arguments": arguments, "environment": environment() }
    }));
    let listener = TcpListener::bind((host, port)).unwrap();
    let loading = Arc::clone(&server);
    let model = PathBuf::from(model);
    thread::spawn(move || loading.load(&model));
    for connection in listener.incoming() {
        let server = Arc::clone(&server);
        thread::spawn(move || server.answer(connection.unwrap()));
    }
}

fn value_of<'arguments>(arguments: &'arguments [String], name: &str) -> Option<&'arguments str> {
    let position = arguments.iter().position(|argument| argument == name)?;
    arguments.get(position + 1).map(String::as_str)
}

/// The variables that concern llama.cpp.
fn environment() -> BTreeMap<String, String> {
    env::vars()
        .filter(|(name, _)| {
            ["LLAMA_", "GGML_", "AIP_"]
                .iter()
                .any(|p| name.starts_with(p))
        })
        .collect()
}

/// Judges a template as `--help` does: status 1 if it cannot be applied.
fn judge_template(file: &Path) -> ! {
    let template = fs::read_to_string(file).unwrap();
    if template.contains("hang") {
        run(&Step::Hang);
    }
    if template.contains("raise_exception") {
        eprintln!("error: the supplied chat template is not supported");
        process::exit(1);
    }
    println!("----- common params -----");
    process::exit(0);
}

/// Lists the devices written beside this program, or none.
fn list_devices() -> ! {
    let beside = env::current_exe().unwrap().with_file_name("devices.txt");
    let devices = fs::read_to_string(beside).unwrap_or("  (none)\n".to_owned());
    // What it finds of each card, its log says, not the list.
    let (found, listed): (Vec<&str>, Vec<&str>) = devices
        .lines()
        .partition(|line| line.contains("ggml_vulkan: "));
    eprintln!("{}", found.join("\n"));
    println!("Available devices:\n{}", listed.join("\n"));
    process::exit(0);
}

/// Starts this program again so that it ignores SIGTERM: a shell ignores
/// it, and a program started in its place inherits that. The standard
/// library cannot do it itself.
#[cfg(unix)]
fn ignore_stop() {
    use std::os::unix::process::CommandExt;

    const DONE: &str = "FAKE_LLAMA_SERVER_IGNORES_STOP";
    if env::var_os(DONE).is_some() {
        return;
    }
    let error = process::Command::new("/bin/sh")
        .args(["-c", r#"trap "" TERM; exec "$0" "$@""#])
        .arg(env::current_exe().unwrap())
        .args(env::args_os().skip(1))
        .env(DONE, "1")
        .exec();
    panic!("{error}");
}

/// Windows has no way to ask: a server is always killed there.
#[cfg(not(unix))]
fn ignore_stop() {}

/// Does a step that needs no connection.
fn run(step: &Step) {
    match step {
        Step::Log(line) => eprintln!("{line}"),
        Step::WaitMs(milliseconds) => thread::sleep(Duration::from_millis(*milliseconds)),
        Step::Exit(status) => process::exit(*status),
        Step::Crash => crash(),
        Step::Hang => loop {
            thread::sleep(Duration::from_secs(3600));
        },
        Step::Event(_) | Step::SignOfLife | Step::Refuse(..) | Step::WaitForReasoningEnd => {
            panic!("not in a reply: {step:?}")
        }
    }
}

/// Ends by a signal, but not by one that writes a core dump.
#[cfg(target_os = "linux")]
fn crash() {
    use rustix::process::{Signal, getpid, kill_process};
    kill_process(getpid(), Signal::KILL).unwrap();
}

#[cfg(not(target_os = "linux"))]
fn crash() {
    process::abort();
}

impl Server {
    fn note(&self, what: &Value) {
        let mut journal = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.journal)
            .unwrap();
        // In one write, so that two threads do not mix their lines.
        journal.write_all(format!("{what}\n").as_bytes()).unwrap();
    }

    fn load(&self, model: &Path) {
        eprintln!("0.00.000.001 I srv    load_model: loading model");
        self.script.loading.iter().for_each(run);
        if self.fitted {
            self.script.loading_fitted.iter().for_each(run);
        }
        let mut start = [0; 8];
        File::open(model).unwrap().read_exact(&mut start).unwrap();
        if start != *b"GGUF\x03\0\0\0" {
            eprintln!("0.00.000.002 E srv    load_model: failed to load model");
            process::exit(1);
        }
        self.ready.store(true, Ordering::SeqCst);
    }

    fn answer(&self, mut connection: TcpStream) {
        let Some(request) = Request::read(&connection) else {
            return;
        };
        let ready = self.ready.load(Ordering::SeqCst);
        if request.path == "/health" {
            let status = if ready { 200 } else { 503 };
            respond(&mut connection, status, &json!({}));
            return;
        }
        let body: Value = serde_json::from_slice(&request.body).unwrap_or_default();
        self.note(&json!({ "request": { "path": request.path, "body": body } }));
        if request.authorization != format!("Bearer {}", self.key) {
            respond(
                &mut connection,
                401,
                &error("Invalid API Key", "authentication_error"),
            );
            return;
        }
        match request.path.as_str() {
            "/v1/chat/completions" => self.reply(&mut connection, &body),
            "/v1/chat/completions/control" => {
                let known = body["id"] == REPLY_ID && body["action"] == "reasoning_end";
                self.reasoning_ended.store(known, Ordering::SeqCst);
                respond(&mut connection, 200, &json!({ "success": known }));
            }
            "/props" => {
                let usual = json!({
                    "temperature": 0.800000011920929, "top_k": 40,
                    "top_p": 0.949999988079071, "min_p": 0.05000000074505806,
                });
                let sampling = self.script.sampling.clone().unwrap_or(usual);
                let settings = json!({ "n_ctx": self.context_size, "params": sampling });
                let properties = json!({
                    "default_generation_settings": settings,
                    "chat_template_caps": { "reasoning_effort_levels": self.script.effort_levels },
                });
                respond(&mut connection, 200, &properties);
            }
            "/apply-template" if self.script.refuses_apply_template => {
                let refusal = error("the template refuses it", "invalid_request_error");
                respond(&mut connection, 400, &refusal);
            }
            "/apply-template" => {
                let prompt = json!({ "prompt": self.apply_template(&body) });
                respond(&mut connection, 200, &prompt);
            }
            "/v1/chat/completions/input_tokens" if self.script.refuses_apply_template => {
                let refusal = error("the template refuses it", "invalid_request_error");
                respond(&mut connection, 400, &refusal);
            }
            "/v1/chat/completions/input_tokens" => {
                let tokens = self.apply_template(&body).split_whitespace().count();
                respond(&mut connection, 200, &json!({ "input_tokens": tokens }));
            }
            other => panic!("the real server has no {other}"),
        }
    }

    /// What the model would read of a request's messages.
    fn apply_template(&self, body: &Value) -> String {
        let mut prompt = String::new();
        for message in body["messages"].as_array().unwrap() {
            if self.script.rereads_reasoning
                && let Some(reasoning) = message["reasoning_content"].as_str()
            {
                prompt.push_str(reasoning);
                prompt.push(' ');
            }
            prompt.push_str(message["content"].as_str().unwrap());
            prompt.push(' ');
        }
        if self.script.obeys_thinking && body["chat_template_kwargs"]["enable_thinking"] == false {
            prompt.push_str("<think></think>");
        }
        prompt
    }

    fn reply(&self, connection: &mut TcpStream, body: &Value) {
        self.reasoning_ended.store(false, Ordering::SeqCst);
        let last = body["messages"].as_array().unwrap().last().unwrap();
        if last["role"] == "assistant" && body["add_generation_prompt"] != false {
            let refusal = error(
                "a reply to go on with, or a new one?",
                "invalid_request_error",
            );
            respond(connection, 400, &refusal);
            return;
        }
        let steps = match &self.script.reply {
            Some(steps) => steps.clone(),
            None => self.tiny_model(body),
        };
        if let Some(Step::Refuse(status, body)) = steps.first() {
            respond(connection, *status, body);
        } else if self.stream(connection, &steps).is_err() {
            self.note(&json!("disconnected"));
        }
    }

    /// What the tiny model answers.
    fn tiny_model(&self, body: &Value) -> Vec<Step> {
        let messages = body["messages"].as_array().unwrap();
        let texts = || {
            messages
                .iter()
                .map(|message| message["content"].as_str().unwrap())
        };
        let words: usize = texts().map(|text| text.split_whitespace().count()).sum();
        if words >= self.context_size {
            return vec![Step::Refuse(
                400,
                error(
                    "the request exceeds the available context size",
                    "exceed_context_size_error",
                ),
            )];
        }
        let max_tokens = usize::try_from(body["max_tokens"].as_u64().unwrap()).unwrap();
        let answer = "Paris est la capitale de la France , célèbre pour ses musées .";
        let last = texts().next_back().unwrap();
        let goes_on = messages.last().unwrap()["role"] == "assistant";
        let mut tokens: Box<dyn Iterator<Item = String>> = if last.contains("capitale") {
            Box::new(answer.split_inclusive(' ').map(str::to_owned))
        } else if goes_on {
            let numbers = last.split(|character: char| !character.is_ascii_digit());
            let counted = numbers
                .filter_map(|number| number.parse::<u32>().ok())
                .next_back();
            Box::new(count_from(counted.map_or(1, |number| number + 1)))
        } else if last.starts_with("Count") {
            Box::new(count_from(1))
        } else {
            Box::new(std::iter::repeat_with(|| "word ".to_owned()))
        };
        let mut steps = vec![Step::Event(delta(
            &json!({ "role": "assistant", "content": null }),
        ))];
        let room = max_tokens.min(self.context_size - words);
        let mut written = 0;
        for token in tokens.by_ref().take(room) {
            steps.push(Step::Event(delta(&json!({ "content": token }))));
            steps.push(Step::WaitMs(1));
            written += 1;
        }
        let why = if written == room { "length" } else { "stop" };
        steps.push(Step::Event(json!({
            "choices": [{ "finish_reason": why, "index": 0, "delta": {} }],
            "id": REPLY_ID,
            "timings": { "predicted_n": written },
        })));
        steps.push(Step::Event(json!("[DONE]")));
        steps
    }

    /// Waits until the reply is asked to end its reasoning.
    fn wait_for_reasoning_end(&self) {
        for _ in 0..1_000 {
            if self.reasoning_ended.load(Ordering::SeqCst) {
                return;
            }
            thread::sleep(Duration::from_millis(5));
        }
        self.note(&json!("never asked to end its reasoning"));
    }

    /// Sends a reply in chunks, as the real server does. Fails when the
    /// other side has closed the connection.
    fn stream(&self, connection: &mut TcpStream, steps: &[Step]) -> io::Result<()> {
        connection.set_nodelay(true)?;
        connection.write_all(
            b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\n\
              Transfer-Encoding: chunked\r\nConnection: close\r\n\r\n",
        )?;
        for step in steps {
            let text = match step {
                // `[DONE]` is not JSON: it is sent without its quotes.
                Step::Event(Value::String(text)) => format!("data: {text}\n\n"),
                Step::Event(event) => format!("data: {event}\n\n"),
                Step::SignOfLife => ":\n\n".to_owned(),
                Step::WaitForReasoningEnd => {
                    self.wait_for_reasoning_end();
                    continue;
                }
                other => {
                    run(other);
                    continue;
                }
            };
            connection.write_all(format!("{:x}\r\n{text}\r\n", text.len()).as_bytes())?;
        }
        connection.write_all(b"0\r\n\r\n")
    }
}

/// The id of every reply, as only one is written at a time.
const REPLY_ID: &str = "chatcmpl-fake";

fn count_from(first: u32) -> impl Iterator<Item = String> {
    (first..).map(|number| format!(" {number},"))
}

/// An event that carries a piece of the reply.
fn delta(delta: &Value) -> Value {
    json!({ "choices": [{ "finish_reason": null, "index": 0, "delta": delta }], "id": REPLY_ID })
}

fn error(message: &str, kind: &str) -> Value {
    json!({ "error": { "code": 400, "message": message, "type": kind } })
}

/// A request, as far as the server looks at it.
struct Request {
    path: String,
    authorization: String,
    body: Vec<u8>,
}

impl Request {
    /// `None` when the connection closes before a whole request.
    fn read(connection: &TcpStream) -> Option<Self> {
        let mut reader = BufReader::new(connection);
        let mut line = String::new();
        reader.read_line(&mut line).ok()?;
        let path = line.split(' ').nth(1)?.to_owned();
        let mut authorization = String::new();
        let mut length = 0;
        loop {
            line.clear();
            reader.read_line(&mut line).ok()?;
            let Some((name, value)) = line.trim_end().split_once(": ") else {
                break;
            };
            match name.to_ascii_lowercase().as_str() {
                "authorization" => value.clone_into(&mut authorization),
                "content-length" => length = value.parse().ok()?,
                _ => {}
            }
        }
        let mut body = vec![0; length];
        reader.read_exact(&mut body).ok()?;
        Some(Self {
            path,
            authorization,
            body,
        })
    }
}

fn respond(connection: &mut TcpStream, status: u16, body: &Value) {
    let body = body.to_string();
    let _ = write!(
        connection,
        "HTTP/1.1 {status} Status\r\nContent-Type: application/json\r\n\
         Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
}
