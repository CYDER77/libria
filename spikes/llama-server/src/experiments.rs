//! One function per question of the spike. Each prints what it measured.

use std::io::{BufRead, BufReader};
use std::ops::ControlFlow;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread::sleep;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::server::{self, Memory, Options, Ready, Server};
use crate::sse::{self, Summary, excerpt, ms};

/// What every experiment is given.
pub struct Setup {
    pub server_dir: PathBuf,
    pub model: PathBuf,
    /// Positional arguments after the model.
    pub rest: Vec<String>,
    /// Arguments after `--`, given to llama-server.
    pub extra: Vec<String>,
    pub logs: PathBuf,
}

impl Setup {
    fn options(&self, model: &Path, label: &str) -> Options {
        let stem = model
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        Options {
            server_dir: self.server_dir.clone(),
            model: model.to_path_buf(),
            extra: self.extra.clone(),
            die_with_parent: false,
            port: None,
            log: self.logs.join(format!("{label}-{stem}.log")),
        }
    }
}

fn start_ready(options: &Options) -> Result<Server, String> {
    let mut server = Server::start(options)?;
    match server.wait_ready(Duration::from_secs(900)) {
        Ready::Up(after) => {
            println!(
                "ready after {} ms (pid {}, port {}, log {}); /health 503 from {}, refused {} times",
                after.as_millis(),
                server.pid(),
                server.port,
                server.log.display(),
                ms(server.first_loading),
                server.refused
            );
            Ok(server)
        }
        Ready::Exited { status, after } => Err(format!(
            "server exited after {} ms with {status}; last lines:\n{}",
            after.as_millis(),
            server::tail(&server.log, 12).join("\n")
        )),
        Ready::TimedOut => Err("server not ready in time".into()),
    }
}

fn memory_line(memory: &Memory) -> String {
    format!(
        "rss {} MiB (anonymous {} MiB, file-backed {} MiB), peak {} MiB, {} threads",
        memory.rss / 1024,
        memory.anon / 1024,
        memory.file / 1024,
        memory.peak / 1024,
        memory.threads
    )
}

fn sampling_line(params: &Value) -> String {
    format!(
        "temperature {} top_k {} top_p {} min_p {} repeat_penalty {}",
        params["temperature"],
        params["top_k"],
        params["top_p"],
        params["min_p"],
        params["repeat_penalty"]
    )
}

fn print_summary(summary: &Summary) {
    println!("  HTTP status: {}", summary.status);
    if summary.status != 200 {
        println!("  error body: {}", excerpt(&summary.error_body, 600));
        return;
    }
    println!("  first SSE lines:");
    for line in &summary.raw_head {
        println!("    {}", excerpt(line, 400));
    }
    println!("  last SSE lines:");
    for line in &summary.raw_tail {
        println!("    {}", excerpt(line, 600));
    }
    println!(
        "  chunks {} (reasoning {}, content {}), SSE comments {}, [DONE] {}, stopped early {}",
        summary.chunks,
        summary.reasoning_chunks,
        summary.content_chunks,
        summary.comments,
        summary.done_marker,
        summary.stopped_early
    );
    println!(
        "  first chunk {}, first reasoning {}, first content {}, total {} ms",
        ms(summary.first_chunk),
        ms(summary.first_reasoning),
        ms(summary.first_content),
        summary.elapsed.as_millis()
    );
    println!("  finish_reason: {:?}", summary.finish_reason);
    println!("  delta keys: {:?}", summary.delta_keys);
    println!("  event keys: {:?}", summary.top_keys);
    println!("  timings: {}", summary.timings.clone().unwrap_or_default());
    println!("  usage: {}", summary.usage.clone().unwrap_or_default());
    println!(
        "  reasoning ({} chars): {}",
        summary.reasoning.chars().count(),
        excerpt(&summary.reasoning, 300)
    );
    println!(
        "  content ({} chars): {}",
        summary.content.chars().count(),
        excerpt(&summary.content, 500)
    );
}

fn user(text: &str) -> Value {
    json!({"role": "user", "content": text})
}

/// Start, readiness, API key, what --fit chose, default sampling, memory,
/// clean stop.
pub fn info(setup: &Setup) -> Result<(), String> {
    let options = setup.options(&setup.model, "info");
    let mut server = start_ready(&options)?;
    println!("memory once ready: {}", memory_line(&server.memory()));

    let key = server.key.clone();
    let checks: [(&str, Option<&str>, &str); 6] = [
        ("/health", None, "no key"),
        ("/v1/models", None, "no key"),
        ("/v1/models", Some("wrong"), "a wrong key"),
        ("/v1/models", Some(key.as_str()), "the key"),
        ("/props", None, "no key"),
        ("/slots", None, "no key"),
    ];
    for (path, key, label) in checks {
        let (status, body) = server.get(path, key)?;
        println!("GET {path} with {label}: {status} {}", excerpt(&body, 90));
    }
    let cmdline = std::fs::read(format!("/proc/{}/cmdline", server.pid())).unwrap_or_default();
    let cmdline = String::from_utf8_lossy(&cmdline).replace('\0', " ");
    println!("key on the command line: {}", cmdline.contains(&key));
    println!("command line: {cmdline}");

    let props = server.get_json("/props")?;
    let settings = &props["default_generation_settings"];
    println!(
        "props: n_ctx {}, total_slots {}, build {}",
        settings["n_ctx"], props["total_slots"], props["build_info"]
    );
    println!("default sampling: {}", sampling_line(&settings["params"]));
    println!("samplers: {}", settings["params"]["samplers"]);
    println!(
        "chat template: {} chars; caps {}",
        props["chat_template"].as_str().map_or(0, str::len),
        props["chat_template_caps"]
    );
    println!("modalities: {}", props["modalities"]);
    let slots = server.get_json("/slots")?;
    for slot in slots.as_array().into_iter().flatten() {
        println!("slot {}: n_ctx {}", slot["id"], slot["n_ctx"]);
    }

    let body = json!({"messages": [user("Say hello in five words.")], "max_tokens": 64});
    let asked = Instant::now();
    let (status, text) = server.post("/v1/chat/completions", &body)?;
    let answer: Value = serde_json::from_str(&text).unwrap_or_default();
    println!(
        "non-streamed chat: {status} in {} ms, finish {}, content {:?}, reasoning {:?}",
        asked.elapsed().as_millis(),
        answer["choices"][0]["finish_reason"],
        excerpt(
            answer["choices"][0]["message"]["content"]
                .as_str()
                .unwrap_or(""),
            120
        ),
        excerpt(
            answer["choices"][0]["message"]["reasoning_content"]
                .as_str()
                .unwrap_or(""),
            120
        ),
    );
    println!("  timings: {}", answer["timings"]);
    let slots = server.get_json("/slots")?;
    println!(
        "sampling of that request: {}",
        sampling_line(&slots[0]["params"])
    );
    println!("memory after one reply: {}", memory_line(&server.memory()));

    println!("log lines of interest:");
    for line in server::grep(
        &server.log,
        &[
            "fit",
            "n_ctx",
            "offload",
            "gpu_layers",
            "system_info",
            "n_threads",
            "chat format",
            "chat template",
            "thinking",
            "reasoning",
            "buffer size",
            "listening",
            "warm",
            "sampling",
            "device",
            "vulkan",
            "cuda",
        ],
    ) {
        println!("  log: {}", excerpt(&line, 220));
    }

    let (took, status, killed) = server.stop();
    println!(
        "stop (SIGTERM): {} ms, status {status:?}, needed SIGKILL {killed}",
        took.as_millis()
    );
    println!("log tail after stop:");
    for line in server::tail(&server.log, 6) {
        println!("  {}", excerpt(&line, 200));
    }
    Ok(())
}

/// One streamed request: rest = prompt, [chat_template_kwargs JSON or -],
/// [max_tokens], [reasoning_format].
pub fn stream(setup: &Setup) -> Result<(), String> {
    let prompt = setup
        .rest
        .first()
        .cloned()
        .unwrap_or_else(|| "Hello!".into());
    let options = setup.options(&setup.model, "stream");
    let server = start_ready(&options)?;
    let mut body = json!({
        "messages": [user(&prompt)],
        "stream": true,
        "max_tokens": setup.rest.get(2).and_then(|n| n.parse::<u32>().ok()).unwrap_or(512),
    });
    if let Some(kwargs) = setup.rest.get(1).filter(|k| k.as_str() != "-") {
        body["chat_template_kwargs"] =
            serde_json::from_str(kwargs).map_err(|e| format!("kwargs: {e}"))?;
    }
    if let Some(format) = setup.rest.get(3) {
        body["reasoning_format"] = json!(format);
    }
    // SPIKE_EXTRA: more request fields, as a JSON object.
    if let Ok(extra) = std::env::var("SPIKE_EXTRA") {
        let extra: Value = serde_json::from_str(&extra).map_err(|e| format!("extra: {e}"))?;
        for (key, value) in extra.as_object().into_iter().flatten() {
            body[key] = value.clone();
        }
    }
    println!("request: {body}");
    let summary = sse::stream_chat(&server, &body, |_| ControlFlow::Continue(()))?;
    print_summary(&summary);
    Ok(())
}

fn n_decoded(slot: &Value) -> Value {
    let next = &slot["next_token"];
    if next.is_array() {
        next[0]["n_decoded"].clone()
    } else {
        next["n_decoded"].clone()
    }
}

/// Does closing the stream stop the generation at once?
pub fn cancel(setup: &Setup) -> Result<(), String> {
    let options = setup.options(&setup.model, "cancel");
    let server = start_ready(&options)?;
    let body = json!({
        "messages": [user("Write a very long story about a lighthouse keeper, at least 3000 words.")],
        "stream": true,
        "max_tokens": 3000,
    });
    let summary = sse::stream_chat(&server, &body, |s| {
        if s.chunks >= 20 {
            ControlFlow::Break(())
        } else {
            ControlFlow::Continue(())
        }
    })?;
    let dropped = Instant::now();
    println!(
        "closed the stream after {} chunks, {} ms",
        summary.chunks,
        summary.elapsed.as_millis()
    );
    let mut first = None;
    let mut idle_at = None;
    let mut last = Value::Null;
    while dropped.elapsed() < Duration::from_secs(60) {
        let slots = server.get_json("/slots")?;
        let slot = slots[0].clone();
        let processing = slot["is_processing"].as_bool().unwrap_or(false);
        if first.is_none() {
            println!(
                "first /slots poll, {} ms after closing: is_processing {processing}, n_decoded {}",
                dropped.elapsed().as_millis(),
                n_decoded(&slot)
            );
            first = Some(slot.clone());
        }
        last = slot;
        if !processing {
            idle_at = Some(dropped.elapsed());
            break;
        }
        sleep(Duration::from_millis(10));
    }
    println!(
        "slot idle {} after closing; n_decoded at the end {}",
        ms(idle_at),
        n_decoded(&last)
    );
    let short = json!({"messages": [user("Say yes.")], "stream": true, "max_tokens": 8});
    let next = sse::stream_chat(&server, &short, |_| ControlFlow::Continue(()))?;
    println!(
        "next request: first content {}, total {} ms",
        ms(next.first_content.or(next.first_reasoning)),
        next.elapsed.as_millis()
    );
    println!("log lines of interest:");
    for line in server::grep(
        &server.log,
        &[
            "cancel",
            "disconnect",
            "closed",
            "stop",
            "release",
            "n_decoded",
            "abort",
        ],
    ) {
        println!("  log: {}", excerpt(&line, 220));
    }
    Ok(())
}

/// What does POST /v1/chat/completions/control with reasoning_end do?
/// rest = [chunks of reasoning before asking to end it].
pub fn control(setup: &Setup) -> Result<(), String> {
    let after_chunks: usize = setup
        .rest
        .first()
        .and_then(|n| n.parse().ok())
        .unwrap_or(40);
    let options = setup.options(&setup.model, "control");
    let server = start_ready(&options)?;
    let body = json!({
        "messages": [user("How many prime numbers are there below 200? Think it through.")],
        "stream": true,
        "max_tokens": 4000,
        "reasoning_control": true,
    });
    let mut asked_at: Option<Instant> = None;
    let mut reasoning_at_ask = 0;
    let mut answer = String::new();
    let mut first_content_after: Option<Duration> = None;
    let mut reasoning_after_first_content = 0;
    let summary = sse::stream_chat(&server, &body, |s| {
        if asked_at.is_none() && s.reasoning_chunks >= after_chunks {
            let id = s.id.clone().unwrap_or_default();
            let asked = Instant::now();
            match server.post(
                "/v1/chat/completions/control",
                &json!({"id": id, "action": "reasoning_end"}),
            ) {
                Ok((status, text)) => {
                    answer = format!("{status} {text} in {} ms", asked.elapsed().as_millis())
                }
                Err(e) => answer = e,
            }
            asked_at = Some(asked);
            reasoning_at_ask = s.reasoning_chunks;
        }
        if let Some(asked) = asked_at {
            if s.content_chunks > 0 && first_content_after.is_none() {
                first_content_after = Some(asked.elapsed());
                reasoning_after_first_content = s.reasoning_chunks;
            }
        }
        ControlFlow::Continue(())
    })?;
    println!("control answered: {answer}");
    println!(
        "reasoning chunks when asked {reasoning_at_ask}, when the answer began {reasoning_after_first_content}, in all {}",
        summary.reasoning_chunks
    );
    println!("first content {} after asking", ms(first_content_after));
    println!(
        "end of the reasoning: …{}",
        excerpt(&tail_chars(&summary.reasoning, 200), 200)
    );
    print_summary(&summary);

    let plain = json!({
        "messages": [user("Is 91 a prime number?")],
        "stream": true,
        "max_tokens": 300,
    });
    let mut refused = String::new();
    sse::stream_chat(&server, &plain, |s| {
        if refused.is_empty() && s.chunks >= 3 {
            refused = match server.post(
                "/v1/chat/completions/control",
                &json!({"id": s.id.clone().unwrap_or_default(), "action": "reasoning_end"}),
            ) {
                Ok((status, text)) => format!("{status} {text}"),
                Err(e) => e,
            };
        }
        ControlFlow::Continue(())
    })?;
    println!("control without reasoning_control: {refused}");
    Ok(())
}

fn tail_chars(text: &str, count: usize) -> String {
    let chars: Vec<char> = text.chars().collect();
    chars[chars.len().saturating_sub(count)..].iter().collect()
}

const SENTENCES: [&str; 12] = [
    "The harbour wall was rebuilt in granite after the storm of the previous winter, and the fishermen paid for half of it.",
    "Every Tuesday the market sold apples, cheese, rope, lamp oil and the newspapers that came by the morning ferry.",
    "The keeper wrote the weather in a green notebook: wind, swell, cloud, visibility and the hour the lamp was lit.",
    "A survey of the coast counted forty-two wrecks between the two capes, most of them during the autumn gales.",
    "The school had one room, a stove, eleven pupils and a teacher who also played the organ on Sundays.",
    "When the telegraph line reached the island, the first message was a price list for salted cod.",
    "The lighthouse lens came from a workshop in Paris and was carried up the stairs in nine crates.",
    "Old charts showed a sandbank to the north that later maps moved two miles to the east.",
    "In summer the population doubled, as families from the mainland rented the cottages by the dunes.",
    "The ferry timetable changed twice a year, and nobody on the island ever trusted the new one.",
    "Sheep grazed on the cliffs, and their wool was spun in the long evenings of February and March.",
    "A small museum kept the bell of a sunken schooner, polished every spring by the same volunteer.",
];

fn filler(tag: &str, index: usize, kind: &str) -> String {
    let mut text = format!("{kind} {tag}{index}: ");
    for j in 0..9 {
        text.push_str(SENTENCES[(index * 7 + j * 5 + tag.len()) % SENTENCES.len()]);
        text.push_str(&format!(" (note {tag}-{index}-{j}) "));
    }
    text
}

fn conversation(tag: &str, pairs: usize) -> Vec<Value> {
    let mut messages = vec![json!({"role": "system", "content": "You are a helpful assistant."})];
    for index in 0..pairs {
        messages.push(user(&filler(tag, index, "Notes")));
        messages.push(json!({"role": "assistant", "content": filler(tag, index, "Summary")}));
    }
    messages
}

/// Time to the first token of each turn of a long conversation, and of a
/// conversation taken up again after another one.
pub fn cache(setup: &Setup) -> Result<(), String> {
    let pairs: usize = setup.rest.first().and_then(|n| n.parse().ok()).unwrap_or(6);
    let options = setup.options(&setup.model, "cache");
    let server = start_ready(&options)?;
    let mut a = conversation("A", pairs);
    let mut b = conversation("B", pairs);
    let questions = [
        "In one sentence, what did the notes say about the lighthouse lens?",
        "And about the ferry timetable?",
        "What about the school?",
        "Name one thing sold at the market.",
        "How many wrecks were counted?",
    ];
    println!("| turn | prompt tokens | from cache | evaluated | prompt ms | first token | total |");
    println!("|---|---|---|---|---|---|---|");
    let turn = |label: &str, messages: &mut Vec<Value>, question: &str| -> Result<(), String> {
        messages.push(user(question));
        let mut body = json!({"messages": messages.clone(), "stream": true, "max_tokens": 48});
        // SPIKE_KWARGS: chat_template_kwargs for every turn, as JSON.
        if let Ok(kwargs) = std::env::var("SPIKE_KWARGS") {
            body["chat_template_kwargs"] = serde_json::from_str(&kwargs).unwrap_or_default();
        }
        let s = sse::stream_chat(&server, &body, |_| ControlFlow::Continue(()))?;
        if s.status != 200 {
            return Err(format!("{label}: {} {}", s.status, s.error_body));
        }
        let timings = s.timings.clone().unwrap_or_default();
        let cached = timings["cache_n"].as_u64().unwrap_or(0);
        let evaluated = timings["prompt_n"].as_u64().unwrap_or(0);
        println!(
            "| {label} | {} | {cached} | {evaluated} | {:.0} | {} | {} ms |",
            cached + evaluated,
            timings["prompt_ms"].as_f64().unwrap_or(0.0),
            ms(s.first_content.or(s.first_reasoning)),
            s.elapsed.as_millis()
        );
        messages.push(json!({"role": "assistant", "content": s.content}));
        Ok(())
    };
    turn("A1 (whole conversation)", &mut a, questions[0])?;
    turn("A2 (next turn)", &mut a, questions[1])?;
    turn("A3 (next turn)", &mut a, questions[2])?;
    turn("B1 (another conversation)", &mut b, questions[0])?;
    turn("A4 (back to A)", &mut a, questions[3])?;
    turn("A5 (next turn)", &mut a, questions[4])?;
    println!("memory: {}", memory_line(&server.memory()));
    println!("log lines of interest:");
    for line in server::grep(
        &server.log,
        &[
            "prompt cache",
            "cache state",
            "cache_ram",
            "restored",
            "saved",
            "similar",
        ],
    ) {
        println!("  log: {}", excerpt(&line, 220));
    }
    Ok(())
}

/// Starts a parent process that starts the server, kills the parent with
/// SIGKILL, and looks whether the server lives on. rest = [mode], mode
/// one of plain, pdeathsig, pdeathsig-thread.
pub fn orphan(setup: &Setup) -> Result<(), String> {
    let mode = setup
        .rest
        .first()
        .cloned()
        .unwrap_or_else(|| "plain".into());
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let mut parent = Command::new(exe)
        .arg("parent")
        .arg(&setup.server_dir)
        .arg(&setup.model)
        .arg(&mode)
        .arg("--")
        .args(&setup.extra)
        .env("SPIKE_LOGS", &setup.logs)
        .stdout(Stdio::piped())
        .spawn()
        .map_err(|e| e.to_string())?;
    let stdout = parent.stdout.take().ok_or("no stdout")?;
    let mut server_pid = 0u32;
    let mut port = 0u16;
    for line in BufReader::new(stdout).lines() {
        let line = line.map_err(|e| e.to_string())?;
        println!("parent says: {line}");
        let words: Vec<&str> = line.split_whitespace().collect();
        if words.first() == Some(&"READY") {
            server_pid = words[1].parse().unwrap_or(0);
            port = words[2].parse().unwrap_or(0);
        }
        if words.first() == Some(&"WAITING") {
            break;
        }
    }
    if server_pid == 0 {
        return Err("the parent did not start a server".into());
    }
    println!("killing the parent (pid {}) with SIGKILL", parent.id());
    let _ = parent.kill();
    let _ = parent.wait();
    sleep(Duration::from_millis(1500));
    let stat = std::fs::read_to_string(format!("/proc/{server_pid}/stat")).ok();
    match stat {
        Some(stat) => {
            let fields: Vec<&str> = stat
                .rsplit(')')
                .next()
                .unwrap_or("")
                .split_whitespace()
                .collect();
            let ppid = fields.get(1).copied().unwrap_or("?");
            let health = server::agent(Duration::from_secs(2))
                .get(&format!("http://127.0.0.1:{port}/health"))
                .call()
                .map(|r| r.status().as_u16().to_string())
                .unwrap_or_else(|e| e.to_string());
            println!(
                "server {server_pid} SURVIVED its parent: state {}, new parent pid {ppid} ({}), /health {health}",
                fields.first().copied().unwrap_or("?"),
                std::fs::read_to_string(format!("/proc/{ppid}/comm"))
                    .unwrap_or_default()
                    .trim()
            );
            // SAFETY: sends a signal to the orphan this experiment made.
            unsafe {
                libc::kill(server_pid as libc::pid_t, libc::SIGKILL);
            }
            println!("killed it");
        }
        None => println!("server {server_pid} is gone: it died with its parent"),
    }
    Ok(())
}

/// The parent of the orphan experiment: starts the server, says so, waits.
pub fn parent(setup: &Setup) -> Result<(), String> {
    let mode = setup.rest.first().cloned().unwrap_or_default();
    let mut options = setup.options(&setup.model, &format!("orphan-{mode}"));
    options.die_with_parent = mode.starts_with("pdeathsig");
    let mut server = if mode == "pdeathsig-thread" {
        // The thread that starts the server ends at once, the process lives.
        std::thread::spawn(move || Server::start(&options))
            .join()
            .map_err(|_| "thread panicked".to_string())??
    } else {
        Server::start(&options)?
    };
    match server.wait_ready(Duration::from_secs(300)) {
        Ready::Up(after) => println!(
            "READY {} {} {}",
            server.pid(),
            server.port,
            after.as_millis()
        ),
        Ready::Exited { status, after } => {
            println!("EXITED {status} after {} ms", after.as_millis());
            println!("WAITING");
            return Ok(());
        }
        Ready::TimedOut => return Err("timed out".into()),
    }
    println!("WAITING");
    loop {
        sleep(Duration::from_secs(1));
    }
}

/// Can the server be given port 0 and say which port it took?
pub fn port_zero(setup: &Setup) -> Result<(), String> {
    let mut options = setup.options(&setup.model, "port0");
    options.port = Some(0);
    let mut server = Server::start(&options)?;
    let started = Instant::now();
    while started.elapsed() < Duration::from_secs(60) {
        if let Ok(Some(status)) = server.child.try_wait() {
            println!("exited: {status}");
            break;
        }
        if !server::grep(&server.log, &["listening", "server is listening"]).is_empty()
            && !server::grep(&server.log, &["model loaded", "all slots are idle"]).is_empty()
        {
            break;
        }
        sleep(Duration::from_millis(50));
    }
    for line in server::grep(&server.log, &["listen", "port", "bind", "error", "address"]) {
        println!("  log: {}", excerpt(&line, 220));
    }
    Ok(())
}

/// Each model: loads or not; if it does, an answer with its own template,
/// the sampling it gets, and thinking turned off.
pub fn models(setup: &Setup) -> Result<(), String> {
    let mut list = vec![setup.model.clone()];
    list.extend(setup.rest.iter().map(PathBuf::from));
    for model in list {
        println!("\n=== {}", model.display());
        let size = std::fs::metadata(&model).map(|m| m.len()).unwrap_or(0);
        println!("size: {:.2} GB", size as f64 / 1e9);
        let options = setup.options(&model, "models");
        let mut server = Server::start(&options)?;
        match server.wait_ready(Duration::from_secs(900)) {
            Ready::Up(after) => println!(
                "LOADED in {} ms (/health 503 from {}, refused {} times)",
                after.as_millis(),
                ms(server.first_loading),
                server.refused
            ),
            Ready::Exited { status, after } => {
                println!(
                    "REFUSED after {} ms: {status} (exit code {:?})",
                    after.as_millis(),
                    status.code()
                );
                for line in server::tail(&server.log, 10) {
                    println!("  last: {}", excerpt(&line, 240));
                }
                continue;
            }
            Ready::TimedOut => {
                println!("NOT READY after 900 s");
                continue;
            }
        }
        println!("memory: {}", memory_line(&server.memory()));
        let props = server.get_json("/props")?;
        let settings = &props["default_generation_settings"];
        println!(
            "n_ctx {}, default sampling: {}",
            settings["n_ctx"],
            sampling_line(&settings["params"])
        );
        println!(
            "template {} chars, caps {}",
            props["chat_template"].as_str().map_or(0, str::len),
            props["chat_template_caps"]
        );
        for line in server::grep(
            &server.log,
            &[
                "fit",
                "offloaded",
                "chat format",
                "thinking",
                "reasoning",
                "general.sampling",
                "error",
                "warn",
            ],
        ) {
            println!("  log: {}", excerpt(&line, 220));
        }
        for (label, kwargs, max_tokens) in [
            ("own template", Value::Null, 2048),
            (
                "enable_thinking false",
                json!({"enable_thinking": false}),
                512,
            ),
        ] {
            let mut body = json!({
                "messages": [user("Bonjour ! Qui es-tu ? Réponds en deux phrases.")],
                "stream": true,
                "max_tokens": max_tokens,
            });
            if !kwargs.is_null() {
                body["chat_template_kwargs"] = kwargs;
            }
            let started = Instant::now();
            let s = sse::stream_chat(&server, &body, |_| {
                if started.elapsed() > Duration::from_secs(300) {
                    ControlFlow::Break(())
                } else {
                    ControlFlow::Continue(())
                }
            })?;
            println!("-- {label}");
            if s.status != 200 {
                println!("  HTTP {}: {}", s.status, excerpt(&s.error_body, 400));
                continue;
            }
            let timings = s.timings.clone().unwrap_or_default();
            println!(
                "  finish {:?}, stopped by the spike {}, {} reasoning chars, prompt {} tokens, {:.1} tokens/s, first token {}",
                s.finish_reason,
                s.stopped_early,
                s.reasoning.chars().count(),
                timings["prompt_n"],
                timings["predicted_per_second"].as_f64().unwrap_or(0.0),
                ms(s.first_reasoning.or(s.first_content))
            );
            println!("  reasoning: {}", excerpt(&s.reasoning, 160));
            println!("  answer: {}", excerpt(&s.content, 400));
            let slots = server.get_json("/slots")?;
            println!("  sampling used: {}", sampling_line(&slots[0]["params"]));
        }
        let (took, status, killed) = server.stop();
        println!(
            "stopped in {} ms, {status:?}, SIGKILL needed {killed}",
            took.as_millis()
        );
    }
    Ok(())
}
