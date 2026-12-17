//! Starts llama-server as a child process and talks to it over HTTP on
//! 127.0.0.1, as LibrIA would.

use std::fs::File;
use std::io::{self, Read};
use std::net::TcpListener;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::thread::sleep;
use std::time::{Duration, Instant};

use serde_json::Value;

/// How to start one server.
pub struct Options {
    /// The folder of an unpacked llama.cpp release (holds `llama-server`).
    pub server_dir: PathBuf,
    pub model: PathBuf,
    /// Arguments added after the fixed ones.
    pub extra: Vec<String>,
    /// Ask Linux to kill the server when the thread that started it dies.
    pub die_with_parent: bool,
    /// None: pick a free port first.
    pub port: Option<u16>,
    /// Where the server's standard output and error go.
    pub log: PathBuf,
}

/// A running llama-server.
pub struct Server {
    pub child: Child,
    pub port: u16,
    pub key: String,
    pub log: PathBuf,
    pub spawned_at: Instant,
    /// When /health first answered 503 (loading), and how often the
    /// connection was refused before an answer.
    pub first_loading: Option<Duration>,
    pub refused: u32,
    agent: ureq::Agent,
}

/// What became of a server asked to get ready.
pub enum Ready {
    Up(Duration),
    Exited { status: ExitStatus, after: Duration },
    TimedOut,
}

/// The memory of a process, from /proc, in KiB.
#[derive(Debug, Default)]
pub struct Memory {
    pub rss: u64,
    pub peak: u64,
    pub anon: u64,
    pub file: u64,
    pub threads: u64,
}

/// Asks the system for a free port, then gives it back for the server to
/// take: another program could take it in between.
pub fn free_port() -> io::Result<u16> {
    let listener = TcpListener::bind(("127.0.0.1", 0))?;
    Ok(listener.local_addr()?.port())
}

/// A random API key, hex-encoded, from the kernel's generator.
pub fn api_key() -> io::Result<String> {
    let mut bytes = [0u8; 24];
    File::open("/dev/urandom")?.read_exact(&mut bytes)?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

pub fn agent(timeout: Duration) -> ureq::Agent {
    let config = ureq::Agent::config_builder()
        .http_status_as_error(false)
        .timeout_global(Some(timeout))
        .build();
    ureq::Agent::new_with_config(config)
}

impl Server {
    pub fn start(options: &Options) -> Result<Server, String> {
        let port = match options.port {
            Some(port) => port,
            None => free_port().map_err(|e| format!("free port: {e}"))?,
        };
        let key = api_key().map_err(|e| format!("api key: {e}"))?;
        let log = File::create(&options.log).map_err(|e| format!("log: {e}"))?;
        let log_too = log.try_clone().map_err(|e| format!("log: {e}"))?;
        let mut command = Command::new(options.server_dir.join("llama-server"));
        command
            .arg("-m")
            .arg(&options.model)
            .args([
                "--host",
                "127.0.0.1",
                "--port",
                &port.to_string(),
                "--no-webui",
            ])
            .args(&options.extra)
            .env("LLAMA_API_KEY", &key)
            .stdin(Stdio::null())
            .stdout(log_too)
            .stderr(log);
        if options.die_with_parent {
            let parent = std::process::id() as libc::pid_t;
            // SAFETY: runs in the child between fork and exec, where only
            // async-signal-safe calls are allowed: prctl, getppid and _exit
            // are. PR_SET_PDEATHSIG is tied to the thread that forks, so
            // that thread must live as long as the server should.
            unsafe {
                command.pre_exec(move || {
                    if libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL) == -1 {
                        return Err(io::Error::last_os_error());
                    }
                    // The parent may have died before prctl took effect.
                    if libc::getppid() != parent {
                        libc::_exit(1);
                    }
                    Ok(())
                });
            }
        }
        let spawned_at = Instant::now();
        let child = command.spawn().map_err(|e| format!("spawn: {e}"))?;
        Ok(Server {
            child,
            port,
            key,
            log: options.log.clone(),
            spawned_at,
            first_loading: None,
            refused: 0,
            agent: agent(Duration::from_secs(3600)),
        })
    }

    pub fn pid(&self) -> u32 {
        self.child.id()
    }

    pub fn url(&self, path: &str) -> String {
        format!("http://127.0.0.1:{}{path}", self.port)
    }

    /// Polls GET /health until it answers 200, the process ends, or the
    /// time is up.
    pub fn wait_ready(&mut self, timeout: Duration) -> Ready {
        let probe = agent(Duration::from_secs(2));
        loop {
            if let Ok(Some(status)) = self.child.try_wait() {
                return Ready::Exited {
                    status,
                    after: self.spawned_at.elapsed(),
                };
            }
            match probe.get(&self.url("/health")).call() {
                Ok(response) if response.status() == 200 => {
                    return Ready::Up(self.spawned_at.elapsed());
                }
                Ok(response) if response.status() == 503 => {
                    self.first_loading.get_or_insert(self.spawned_at.elapsed());
                }
                Ok(_) => {}
                Err(_) => self.refused += 1,
            }
            if self.spawned_at.elapsed() > timeout {
                return Ready::TimedOut;
            }
            sleep(Duration::from_millis(20));
        }
    }

    /// GET with or without the API key; the status and body.
    pub fn get(&self, path: &str, key: Option<&str>) -> Result<(u16, String), String> {
        let mut request = self.agent.get(&self.url(path));
        if let Some(key) = key {
            request = request.header("Authorization", format!("Bearer {key}"));
        }
        let response = request.call().map_err(|e| format!("GET {path}: {e}"))?;
        let status = response.status().as_u16();
        let body = response
            .into_body()
            .read_to_string()
            .map_err(|e| format!("GET {path} body: {e}"))?;
        Ok((status, body))
    }

    pub fn get_json(&self, path: &str) -> Result<Value, String> {
        let (status, body) = self.get(path, Some(&self.key.clone()))?;
        if status != 200 {
            return Err(format!("GET {path}: {status} {body}"));
        }
        serde_json::from_str(&body).map_err(|e| format!("GET {path} json: {e}"))
    }

    pub fn post(&self, path: &str, body: &Value) -> Result<(u16, String), String> {
        let response = self
            .agent
            .post(&self.url(path))
            .header("Authorization", format!("Bearer {}", self.key))
            .header("Content-Type", "application/json")
            .send(body.to_string())
            .map_err(|e| format!("POST {path}: {e}"))?;
        let status = response.status().as_u16();
        let text = response
            .into_body()
            .with_config()
            .limit(64 * 1024 * 1024)
            .read_to_string()
            .map_err(|e| format!("POST {path} body: {e}"))?;
        Ok((status, text))
    }

    /// Starts a request and hands back the body to read as it comes.
    pub fn post_stream(
        &self,
        path: &str,
        body: &Value,
    ) -> Result<(u16, ureq::BodyReader<'static>), String> {
        let response = self
            .agent
            .post(&self.url(path))
            .header("Authorization", format!("Bearer {}", self.key))
            .header("Content-Type", "application/json")
            .send(body.to_string())
            .map_err(|e| format!("POST {path}: {e}"))?;
        let status = response.status().as_u16();
        Ok((status, response.into_body().into_reader()))
    }

    pub fn memory(&self) -> Memory {
        memory_of(self.pid())
    }

    /// SIGTERM, then waits; SIGKILL after 15 s. The time it took and how
    /// the process ended.
    pub fn stop(&mut self) -> (Duration, Option<ExitStatus>, bool) {
        let asked = Instant::now();
        // SAFETY: kill only sends a signal to our own child's pid.
        unsafe {
            libc::kill(self.pid() as libc::pid_t, libc::SIGTERM);
        }
        while asked.elapsed() < Duration::from_secs(15) {
            if let Ok(Some(status)) = self.child.try_wait() {
                return (asked.elapsed(), Some(status), false);
            }
            sleep(Duration::from_millis(5));
        }
        let _ = self.child.kill();
        let status = self.child.wait().ok();
        (asked.elapsed(), status, true)
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        // The spike itself leaves no server behind.
        if let Ok(None) = self.child.try_wait() {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}

pub fn memory_of(pid: u32) -> Memory {
    let mut memory = Memory::default();
    let Ok(status) = std::fs::read_to_string(format!("/proc/{pid}/status")) else {
        return memory;
    };
    for line in status.lines() {
        let mut parts = line.split_whitespace();
        let (Some(name), Some(value)) = (parts.next(), parts.next()) else {
            continue;
        };
        let value: u64 = value.parse().unwrap_or(0);
        match name {
            "VmRSS:" => memory.rss = value,
            "VmHWM:" => memory.peak = value,
            "RssAnon:" => memory.anon = value,
            "RssFile:" => memory.file = value,
            "Threads:" => memory.threads = value,
            _ => {}
        }
    }
    memory
}

/// The last lines of a log.
pub fn tail(log: &Path, count: usize) -> Vec<String> {
    let text = std::fs::read_to_string(log).unwrap_or_default();
    let lines: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
    let start = lines.len().saturating_sub(count);
    lines[start..].iter().map(|l| l.to_string()).collect()
}

/// The lines of a log that contain any of the patterns, case ignored.
pub fn grep(log: &Path, patterns: &[&str]) -> Vec<String> {
    let text = std::fs::read_to_string(log).unwrap_or_default();
    text.lines()
        .filter(|line| {
            let lower = line.to_lowercase();
            patterns.iter().any(|p| lower.contains(&p.to_lowercase()))
        })
        .map(|l| l.to_string())
        .collect()
}
