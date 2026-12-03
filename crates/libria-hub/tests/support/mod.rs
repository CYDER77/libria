//! A fake Hugging Face hub for the tests: a small HTTP server on this
//! machine that answers the requests LibrIA makes the way the real hub
//! does, from content the test gives it. It records every request, and can
//! be told to misbehave: refuse requests for being too many, never answer,
//! cut a download short, or ignore byte ranges.
//!
//! Hand-written on `std::net` rather than taken from a mock-server crate,
//! because the tests need to drop a connection in the middle of a file.
//! Each connection carries one request and is closed after its answer.

// Each test file uses a part of it. And it is test code: failing loudly
// is the point.
#![allow(dead_code, clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::io::{Read, Write};
use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use libria_application::contract::model_catalog::CatalogContent;
use libria_application::contract::model_downloader::ServedFile;
use libria_hub::HubOptions;
use serde_json::{Value, json};

/// Options that reach `endpoint` and give up quickly: no retry, and 2
/// seconds of silence at most.
pub fn options(endpoint: &str) -> HubOptions {
    HubOptions {
        endpoint: endpoint.to_owned(),
        connect_timeout: Duration::from_secs(2),
        read_timeout: Duration::from_secs(2),
        retries: 0,
    }
}

/// How long a silent hub keeps a request without answering: much longer
/// than the read timeout the tests set for it.
const SILENCE: Duration = Duration::from_secs(3);

/// How long a stalling hub sends nothing more of a file before it closes
/// the connection.
const STALL: Duration = Duration::from_secs(3);

/// The size of each piece of a file the hub sends, with a short pause
/// after each, so the client reads a file in several pieces.
const PIECE: usize = 16 * 1024;

/// A request the hub received.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Request {
    /// "GET", "HEAD"...
    pub method: String,
    /// The path, decoded: "/api/models", "/owner/name/resolve/main/file".
    pub path: String,
    /// The query parameters, decoded, in their order.
    pub query: Vec<(String, String)>,
    /// The `Range` header, when there was one.
    pub range: Option<String>,
    /// The `Authorization` header, when there was one.
    pub authorization: Option<String>,
}

impl Request {
    /// The value of the query parameter `name`, if given.
    pub fn parameter(&self, name: &str) -> Option<&str> {
        self.query
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.as_str())
    }
}

/// A repository the hub knows.
#[derive(Debug, Clone)]
struct Repository {
    id: String,
    licence: Option<String>,
    downloads: u64,
    gated: bool,
    /// Whether the hub tags it "gguf", as it does every repository with a
    /// GGUF file.
    gguf: bool,
    files: Vec<HostedFile>,
}

/// A file of a repository.
#[derive(Debug, Clone)]
struct HostedFile {
    path: String,
    size: u64,
    /// The SHA-256 the hub publishes, for files stored with Git LFS.
    lfs_sha256: Option<String>,
    /// The bytes served, for files a test downloads.
    content: Option<Vec<u8>>,
    /// Where the next download of the file loses its connection, once.
    drops_at: Option<u64>,
}

/// How the hub answers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mood {
    Normal,
    /// Every request gets 429, asking to wait 7 seconds.
    TooManyRequests,
    /// No request ever gets an answer.
    Silent,
}

#[derive(Debug)]
struct State {
    repositories: Vec<Repository>,
    mood: Mood,
    ignores_ranges: bool,
    /// The byte of every file after which the hub stops sending.
    stalls_at: Option<u64>,
    requests: Vec<Request>,
}

/// The fake hub. It listens on a free port of 127.0.0.1 until dropped.
pub struct FakeHub {
    address: SocketAddr,
    state: Arc<Mutex<State>>,
    stopping: Arc<AtomicBool>,
    accepting: Option<JoinHandle<()>>,
}

impl FakeHub {
    /// A hub that knows no repository yet.
    pub fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let state = Arc::new(Mutex::new(State {
            repositories: Vec::new(),
            mood: Mood::Normal,
            ignores_ranges: false,
            stalls_at: None,
            requests: Vec::new(),
        }));
        let stopping = Arc::new(AtomicBool::new(false));
        let accepting = {
            let state = Arc::clone(&state);
            let stopping = Arc::clone(&stopping);
            thread::spawn(move || accept(&listener, &state, &stopping))
        };
        Self {
            address,
            state,
            stopping,
            accepting: Some(accepting),
        }
    }

    /// An address where nothing listens, as when the network is down.
    pub fn unreachable_endpoint() -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        drop(listener);
        format!("http://{address}")
    }

    /// The hub's address.
    pub fn endpoint(&self) -> String {
        format!("http://{}", self.address)
    }

    /// The same hub, holding the repositories and files of `content`. As
    /// on the real hub, each repository also has files that are not GGUF,
    /// and another repository with no GGUF file at all is there too: the
    /// catalogue must leave them out.
    pub fn with_catalog(self, content: &CatalogContent) -> Self {
        {
            let mut state = self.state();
            for repository in &content.repositories {
                let mut files = noise_files();
                files.extend(repository.files.iter().map(|file| HostedFile {
                    path: file.name().to_owned(),
                    size: file.size_bytes(),
                    lfs_sha256: Some(file.sha256().as_hex().to_owned()),
                    content: None,
                    drops_at: None,
                }));
                state.repositories.push(Repository {
                    id: repository.model.repository.as_str().to_owned(),
                    licence: repository.model.licence.clone(),
                    downloads: repository.model.downloads,
                    gated: repository.model.gated,
                    gguf: true,
                    files,
                });
            }
            state.repositories.push(Repository {
                id: "noise/Not-A-GGUF-Model".to_owned(),
                licence: Some("mit".to_owned()),
                downloads: 9_999_999,
                gated: false,
                gguf: false,
                files: noise_files(),
            });
        }
        self
    }

    /// The same hub, serving `files` for download.
    pub fn serving(self, files: &[ServedFile]) -> Self {
        {
            let mut state = self.state();
            for served in files {
                let id = served.file.repository.as_str();
                let hosted = HostedFile {
                    path: served.file.file.name().to_owned(),
                    size: served.content.len() as u64,
                    lfs_sha256: Some(served.file.file.sha256().as_hex().to_owned()),
                    content: Some(served.content.clone()),
                    drops_at: served.connection_drops_at,
                };
                repository_mut(&mut state, id).files.push(hosted);
            }
        }
        self
    }

    /// The same hub, where `repository` also has a file at `path` of
    /// `size` bytes, published with `lfs_sha256` when it is stored with Git
    /// LFS. The repository is created, tagged "gguf", when missing.
    pub fn with_file(
        self,
        repository: &str,
        path: &str,
        size: u64,
        lfs_sha256: Option<&str>,
    ) -> Self {
        repository_mut(&mut self.state(), repository)
            .files
            .push(HostedFile {
                path: path.to_owned(),
                size,
                lfs_sha256: lfs_sha256.map(str::to_owned),
                content: None,
                drops_at: None,
            });
        self
    }

    /// The same hub, where `repository` is gated: downloading its files is
    /// refused without the publisher's approval.
    pub fn gating(self, repository: &str) -> Self {
        repository_mut(&mut self.state(), repository).gated = true;
        self
    }

    /// The same hub, answering every request with "too many requests".
    pub fn refusing_too_many_requests(self) -> Self {
        self.state().mood = Mood::TooManyRequests;
        self
    }

    /// The same hub, never answering any request.
    pub fn silent(self) -> Self {
        self.state().mood = Mood::Silent;
        self
    }

    /// The same hub, sending whole files even when asked for a range.
    pub fn ignoring_ranges(self) -> Self {
        self.state().ignores_ranges = true;
        self
    }

    /// The same hub, which sends every file up to its byte `at`, then
    /// nothing more for [`STALL`], the connection still open, as a server
    /// that hangs; then it closes the connection.
    pub fn stalling_at(self, at: u64) -> Self {
        self.state().stalls_at = Some(at);
        self
    }

    /// Every request received so far, oldest first.
    pub fn requests(&self) -> Vec<Request> {
        self.state().requests.clone()
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap()
    }
}

impl Drop for FakeHub {
    fn drop(&mut self) {
        self.stopping.store(true, Ordering::SeqCst);
        // Wakes the accepting thread up so it sees it must stop.
        let _ = TcpStream::connect(self.address);
        if let Some(accepting) = self.accepting.take() {
            let _ = accepting.join();
        }
    }
}

/// The files most repositories have besides their models.
fn noise_files() -> Vec<HostedFile> {
    let plain = |path: &str, size| HostedFile {
        path: path.to_owned(),
        size,
        lfs_sha256: None,
        content: None,
        drops_at: None,
    };
    vec![
        plain(".gitattributes", 1_519),
        plain("README.md", 4_856),
        HostedFile {
            lfs_sha256: Some("cd".repeat(32)),
            ..plain("model.safetensors", 988_097_824)
        },
    ]
}

/// The repository `id`, created and tagged "gguf" when missing.
fn repository_mut<'a>(state: &'a mut State, id: &str) -> &'a mut Repository {
    let position = match state.repositories.iter().position(|r| r.id == id) {
        Some(position) => position,
        None => {
            state.repositories.push(Repository {
                id: id.to_owned(),
                licence: None,
                downloads: 0,
                gated: false,
                gguf: true,
                files: Vec::new(),
            });
            state.repositories.len() - 1
        }
    };
    &mut state.repositories[position]
}

fn accept(listener: &TcpListener, state: &Arc<Mutex<State>>, stopping: &AtomicBool) {
    for stream in listener.incoming() {
        if stopping.load(Ordering::SeqCst) {
            return;
        }
        let Ok(stream) = stream else { continue };
        let state = Arc::clone(state);
        thread::spawn(move || serve(stream, &state));
    }
}

/// Reads one request from `stream` and answers it.
fn serve(mut stream: TcpStream, state: &Mutex<State>) {
    let Some(request) = read_request(&mut stream) else {
        return;
    };
    let mood = {
        let mut state = state.lock().unwrap();
        state.requests.push(request.clone());
        state.mood
    };
    match mood {
        Mood::Silent => thread::sleep(SILENCE),
        Mood::TooManyRequests => respond(
            &mut stream,
            429,
            &[("Retry-After", "7".to_owned())],
            br#"{"error":"You have exceeded our rate limit."}"#,
        ),
        Mood::Normal => route(&mut stream, &request, state),
    }
}

fn route(stream: &mut TcpStream, request: &Request, state: &Mutex<State>) {
    let segments: Vec<&str> = request.path.split('/').filter(|s| !s.is_empty()).collect();
    match (request.method.as_str(), segments.as_slice()) {
        ("GET", ["api", "models"]) => list_models(stream, request, state),
        ("GET", ["api", "models", owner, name, "tree", "main", ..]) => {
            list_tree(stream, request, &format!("{owner}/{name}"), state);
        }
        (method, [owner, name, "resolve", "main", path @ ..]) => {
            let head = method == "HEAD";
            resolve(
                stream,
                request,
                &format!("{owner}/{name}"),
                &path.join("/"),
                head,
                state,
            );
        }
        _ => not_found(stream, "Entry not found"),
    }
}

/// `GET /api/models`: the repositories whose id contains `search`, only
/// those tagged with `filter` when given, at most `limit`. Whether they are
/// gated comes only with `full=true`, as on the real hub.
fn list_models(stream: &mut TcpStream, request: &Request, state: &Mutex<State>) {
    let search = request.parameter("search").unwrap_or("").to_lowercase();
    let only_gguf = request.parameter("filter") == Some("gguf");
    let full = request.parameter("full") == Some("true");
    let limit: usize = request
        .parameter("limit")
        .map_or(1000, |limit| limit.parse().unwrap());
    let state = state.lock().unwrap();
    let items: Vec<Value> = state
        .repositories
        .iter()
        .filter(|repository| !only_gguf || repository.gguf)
        .filter(|repository| repository.id.to_lowercase().contains(&search))
        .take(limit)
        .map(|repository| model_json(repository, full))
        .collect();
    drop(state);
    respond_json(stream, 200, &json!(items));
}

fn model_json(repository: &Repository, full: bool) -> Value {
    let mut tags = Vec::new();
    if repository.gguf {
        tags.push("gguf".to_owned());
    }
    if let Some(licence) = &repository.licence {
        tags.push(format!("license:{licence}"));
    }
    tags.push("region:us".to_owned());
    let mut model = json!({
        "_id": "0".repeat(24),
        "id": repository.id,
        "modelId": repository.id,
        "likes": 3,
        "private": false,
        "downloads": repository.downloads,
        "tags": tags,
        "createdAt": "2024-09-19T01:56:27.000Z",
    });
    if full {
        let gated = if repository.gated {
            json!("manual")
        } else {
            json!(false)
        };
        let siblings: Vec<Value> = repository
            .files
            .iter()
            .map(|file| json!({ "rfilename": file.path }))
            .collect();
        model["gated"] = gated;
        model["siblings"] = json!(siblings);
    }
    model
}

/// `GET /api/models/{id}/tree/main`: the repository's files, and the
/// folders they are in. Only the top level without `recursive=true`. A
/// repository the hub does not have gets 401, as on the real hub without a
/// token.
fn list_tree(stream: &mut TcpStream, request: &Request, id: &str, state: &Mutex<State>) {
    let recursive = request.parameter("recursive") == Some("true");
    let state = state.lock().unwrap();
    let Some(repository) = state.repositories.iter().find(|r| r.id == id) else {
        drop(state);
        return unauthorized(stream, None);
    };
    let mut entries = Vec::new();
    let mut folders: Vec<&str> = Vec::new();
    for file in &repository.files {
        if let Some((folder, _)) = file.path.rsplit_once('/') {
            if !folders.contains(&folder) {
                folders.push(folder);
                entries.push(json!({
                    "type": "directory",
                    "oid": "1".repeat(40),
                    "size": 0,
                    "path": folder,
                }));
            }
            if !recursive {
                continue;
            }
        }
        let mut entry = json!({
            "type": "file",
            "oid": "2".repeat(40),
            "size": file.size,
            "path": file.path,
        });
        if let Some(sha256) = &file.lfs_sha256 {
            entry["lfs"] = json!({ "oid": sha256, "size": file.size, "pointerSize": 135 });
        }
        entries.push(entry);
    }
    drop(state);
    respond_json(stream, 200, &json!(entries));
}

/// `HEAD` or `GET` on `/{id}/resolve/main/{path}`: the file's metadata or
/// its bytes, the range asked for only (unless told to ignore ranges).
fn resolve(
    stream: &mut TcpStream,
    request: &Request,
    id: &str,
    path: &str,
    head: bool,
    state: &Mutex<State>,
) {
    let mut state = state.lock().unwrap();
    let ignores_ranges = state.ignores_ranges;
    let stalls_at = state.stalls_at;
    let Some(repository) = state.repositories.iter_mut().find(|r| r.id == id) else {
        drop(state);
        return unauthorized(stream, None);
    };
    if repository.gated {
        drop(state);
        return unauthorized(stream, Some("GatedRepo"));
    }
    let Some(file) = repository.files.iter_mut().find(|f| f.path == path) else {
        drop(state);
        return not_found(stream, "Entry not found");
    };
    let Some(content) = file.content.clone() else {
        drop(state);
        return not_found(stream, "Entry not found");
    };
    let sha256 = file.lfs_sha256.clone().unwrap_or_default();
    let drops_at = if head { None } else { file.drops_at.take() };
    drop(state);

    let total = content.len();
    let range = request
        .range
        .as_deref()
        .filter(|_| !ignores_ranges)
        .map(|range| parse_range(range, total));
    let (status, start, end) = match range {
        Some((start, end)) => (206, start, end),
        None => (200, 0, total),
    };
    let mut headers = vec![
        ("ETag", format!("\"{sha256}\"")),
        ("X-Repo-Commit", "3".repeat(40)),
        ("Accept-Ranges", "bytes".to_owned()),
        ("Content-Type", "application/octet-stream".to_owned()),
        ("Content-Length", (end - start).to_string()),
    ];
    if status == 206 {
        headers.push((
            "Content-Range",
            format!("bytes {start}-{}/{total}", end - 1),
        ));
    }
    if write_head(stream, status, &headers).is_err() || head {
        return;
    }
    send_body(stream, &content, (start, end), drops_at, stalls_at);
}

/// Sends `content[start..end]` in pieces. Once the file's byte `drops_at`
/// is reached, if set, drops the connection; once its byte `stalls_at` is
/// reached, if set, sends nothing more for [`STALL`] first.
fn send_body(
    stream: &mut TcpStream,
    content: &[u8],
    (start, end): (usize, usize),
    drops_at: Option<u64>,
    stalls_at: Option<u64>,
) {
    let stop = drops_at
        .or(stalls_at)
        .map_or(end, |at| (at as usize).clamp(start, end));
    let mut position = start;
    while position < stop {
        let piece_end = (position + PIECE).min(stop);
        if stream.write_all(&content[position..piece_end]).is_err() || stream.flush().is_err() {
            // The client went away, as when it cancels.
            return;
        }
        position = piece_end;
        thread::sleep(Duration::from_millis(1));
    }
    if stop < end {
        if stalls_at.is_some() {
            thread::sleep(STALL);
        }
        let _ = stream.shutdown(Shutdown::Both);
    }
}

/// The start (included) and end (excluded) of `range`, "bytes=S-E" or
/// "bytes=S-", in a file of `total` bytes.
fn parse_range(range: &str, total: usize) -> (usize, usize) {
    let (start, end) = range
        .strip_prefix("bytes=")
        .unwrap()
        .split_once('-')
        .unwrap();
    let start = start.parse().unwrap();
    let end = if end.is_empty() {
        total
    } else {
        end.parse::<usize>().unwrap() + 1
    };
    (start, end.min(total))
}

/// The hub's answer to a missing or private repository, or to a gated
/// file when `error_code` says so.
fn unauthorized(stream: &mut TcpStream, error_code: Option<&str>) {
    let mut headers = vec![(
        "X-Error-Message",
        "Invalid username or password.".to_owned(),
    )];
    if let Some(code) = error_code {
        headers.push(("X-Error-Code", code.to_owned()));
    }
    respond(
        stream,
        401,
        &headers,
        br#"{"error":"Invalid username or password."}"#,
    );
}

fn not_found(stream: &mut TcpStream, message: &str) {
    respond(
        stream,
        404,
        &[("X-Error-Code", "EntryNotFound".to_owned())],
        json!({ "error": message }).to_string().as_bytes(),
    );
}

fn respond_json(stream: &mut TcpStream, status: u16, body: &Value) {
    respond(stream, status, &[], body.to_string().as_bytes());
}

fn respond(stream: &mut TcpStream, status: u16, headers: &[(&str, String)], body: &[u8]) {
    let mut headers = headers.to_vec();
    headers.push(("Content-Type", "application/json".to_owned()));
    headers.push(("Content-Length", body.len().to_string()));
    if write_head(stream, status, &headers).is_ok() {
        let _ = stream.write_all(body);
        let _ = stream.flush();
    }
}

fn write_head(
    stream: &mut TcpStream,
    status: u16,
    headers: &[(&str, String)],
) -> std::io::Result<()> {
    let reason = match status {
        200 => "OK",
        206 => "Partial Content",
        401 => "Unauthorized",
        404 => "Not Found",
        429 => "Too Many Requests",
        _ => "Other",
    };
    let mut head = format!("HTTP/1.1 {status} {reason}\r\nConnection: close\r\n");
    for (name, value) in headers {
        head.push_str(&format!("{name}: {value}\r\n"));
    }
    head.push_str("\r\n");
    stream.write_all(head.as_bytes())?;
    stream.flush()
}

/// Reads a request's line and headers (the requests LibrIA makes have no
/// body), or `None` when the client closed the connection first.
fn read_request(stream: &mut TcpStream) -> Option<Request> {
    let mut bytes = Vec::new();
    let mut buffer = [0; 4096];
    while !bytes.windows(4).any(|window| window == b"\r\n\r\n") {
        let read = stream.read(&mut buffer).ok()?;
        if read == 0 {
            return None;
        }
        bytes.extend_from_slice(&buffer[..read]);
    }
    let text = String::from_utf8_lossy(&bytes);
    let mut lines = text.split("\r\n");
    let mut request_line = lines.next()?.split_whitespace();
    let method = request_line.next()?.to_owned();
    let target = request_line.next()?;
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    let headers: Vec<(&str, &str)> = lines.filter_map(|line| line.split_once(':')).collect();
    let header = |wanted: &str| {
        headers
            .iter()
            .find(|(name, _)| name.eq_ignore_ascii_case(wanted))
            .map(|(_, value)| value.trim().to_owned())
    };
    Some(Request {
        method,
        path: decode(path, false),
        query: query
            .split('&')
            .filter(|pair| !pair.is_empty())
            .map(|pair| {
                let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
                (decode(key, true), decode(value, true))
            })
            .collect(),
        range: header("range"),
        authorization: header("authorization"),
    })
}

/// Decodes the `%XX` escapes of `text`, and `+` as a space in a query.
fn decode(text: &str, query: bool) -> String {
    let bytes = text.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        match bytes[index] {
            b'%' if index + 2 < bytes.len() => {
                let hex = std::str::from_utf8(&bytes[index + 1..index + 3]).unwrap();
                decoded.push(u8::from_str_radix(hex, 16).unwrap());
                index += 3;
            }
            b'+' if query => {
                decoded.push(b' ');
                index += 1;
            }
            byte => {
                decoded.push(byte);
                index += 1;
            }
        }
    }
    String::from_utf8(decoded).unwrap()
}
