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
use libria_domain::{
    CatalogTemplate, Checksum, FormatFacts, ModelFile, ModelFormat, RepositoryFacts,
};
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

    /// Every value of the query parameter `name`, which may be given more
    /// than once, in their order.
    pub fn parameters(&self, name: &str) -> Vec<&str> {
        self.query
            .iter()
            .filter(|(key, _)| key == name)
            .map(|(_, value)| value.as_str())
            .collect()
    }
}

/// A repository the hub knows.
#[derive(Debug, Clone)]
struct Repository {
    id: String,
    licence: Option<String>,
    downloads: u64,
    /// Whether the hub tags it "gguf", as it does every repository with a
    /// GGUF file.
    gguf: bool,
    /// Whether the hub tags it "safetensors", as it does every repository
    /// with a safetensors file.
    safetensors: bool,
    /// The task the hub files it under, such as "text-generation".
    pipeline_tag: Option<String>,
    /// What the hub knows of its models, and whether it is gated.
    facts: RepositoryFacts,
    files: Vec<HostedFile>,
}

impl Repository {
    /// A public repository `id`, tagged "gguf" only, with no file yet.
    fn gguf(id: &str) -> Self {
        Self {
            id: id.to_owned(),
            licence: None,
            downloads: 0,
            gguf: true,
            safetensors: false,
            pipeline_tag: None,
            facts: RepositoryFacts::default(),
            files: Vec::new(),
        }
    }
}

/// A file of a repository.
#[derive(Debug, Clone)]
struct HostedFile {
    path: String,
    size: u64,
    /// The SHA-256 the hub publishes, for files stored with Git LFS.
    lfs_sha256: Option<String>,
    /// The Git blob id the hub publishes for a file stored in Git itself;
    /// for a file stored with Git LFS, the hub's id is that of its pointer,
    /// which nothing reads.
    git_oid: String,
    /// The bytes served, for files a test downloads.
    content: Option<Vec<u8>>,
    /// Where the next download of the file loses its connection, once.
    drops_at: Option<u64>,
}

/// A token the hub accepts, and what it opens.
#[derive(Debug, Clone)]
struct Account {
    token: String,
    name: String,
    /// The gated repositories whose publisher let the account in.
    let_into: Vec<String>,
    /// For a token whose permissions were chosen one by one: whether it may
    /// read gated repositories. A token made to read may.
    fine_grained: Option<bool>,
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
    /// The hub's address, which the links to its next pages start with.
    endpoint: String,
    repositories: Vec<Repository>,
    /// The most repositories one page of a search gives, whatever the
    /// limit asked for.
    models_per_page: usize,
    mood: Mood,
    ignores_ranges: bool,
    /// The byte of every file after which the hub stops sending.
    stalls_at: Option<u64>,
    accounts: Vec<Account>,
    /// The server the hub sends downloads to, when it does not serve the
    /// files itself.
    files_at: Option<String>,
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
            endpoint: format!("http://{address}"),
            repositories: Vec::new(),
            models_per_page: 1000,
            mood: Mood::Normal,
            ignores_ranges: false,
            stalls_at: None,
            accounts: Vec::new(),
            files_at: None,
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

    /// The same hub, holding the repositories and files of `content`,
    /// tagged with the formats each one offers. As on the real hub, other
    /// repositories are there too, more downloaded: one with neither
    /// format, one of safetensors files for a task other than text
    /// generation, and one of GGUF files that speak rather than write. The
    /// catalogue must leave them out.
    pub fn with_catalog(self, content: &CatalogContent) -> Self {
        {
            let mut state = self.state();
            for repository in &content.repositories {
                let model = &repository.model;
                let safetensors = model.formats.contains(&ModelFormat::Safetensors);
                state.repositories.push(Repository {
                    id: model.repository.as_str().to_owned(),
                    licence: model.licence.clone(),
                    downloads: model.downloads,
                    gguf: model.formats.contains(&ModelFormat::Gguf),
                    safetensors,
                    pipeline_tag: safetensors.then(|| "text-generation".to_owned()),
                    facts: model.facts.clone(),
                    files: repository.files.iter().map(hosted).collect(),
                });
            }
            state.repositories.push(Repository {
                licence: Some("mit".to_owned()),
                downloads: 9_999_999,
                gguf: false,
                pipeline_tag: Some("text-generation".to_owned()),
                files: noise_files(),
                ..Repository::gguf("noise/Not-A-Model")
            });
            state.repositories.push(Repository {
                downloads: 8_888_888,
                gguf: false,
                safetensors: true,
                pipeline_tag: Some("image-classification".to_owned()),
                facts: RepositoryFacts {
                    safetensors: naming("vit"),
                    ..RepositoryFacts::default()
                },
                files: noise_files(),
                ..Repository::gguf("noise/Image-Classifier")
            });
            state.repositories.push(Repository {
                downloads: 7_777_777,
                pipeline_tag: Some("text-to-speech".to_owned()),
                facts: RepositoryFacts {
                    gguf: naming("qwen3tts"),
                    ..RepositoryFacts::default()
                },
                files: noise_files(),
                ..Repository::gguf("noise/Text-To-Speech-GGUF")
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
                    size: served.content.len() as u64,
                    content: Some(served.content.clone()),
                    drops_at: served.connection_drops_at,
                    ..hosted(&served.file.file)
                };
                repository_mut(&mut state, id).files.push(hosted);
            }
        }
        self
    }

    /// The same hub, where `repository` also has a file at `path` of
    /// `size` bytes, published with `lfs_sha256` when it is stored with Git
    /// LFS, and with a Git blob id of 40 "2" otherwise. The repository is
    /// created, tagged "gguf", when missing.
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
                lfs_sha256: lfs_sha256.map(str::to_owned),
                ..plain(path, size)
            });
        self
    }

    /// The same hub, where `repository` also has a file at `path` of
    /// `size` bytes, stored in Git, whose blob id the hub gives as
    /// `git_oid`. The repository is created, tagged "gguf", when missing.
    pub fn with_git_file(self, repository: &str, path: &str, size: u64, git_oid: &str) -> Self {
        repository_mut(&mut self.state(), repository)
            .files
            .push(HostedFile {
                git_oid: git_oid.to_owned(),
                ..plain(path, size)
            });
        self
    }

    /// The same hub, where `repository` is gated: downloading its files is
    /// refused without the publisher's approval.
    pub fn gating(self, repository: &str) -> Self {
        repository_mut(&mut self.state(), repository).facts.gated = true;
        self
    }

    /// The same hub, which accepts `token`, made to read, of the account
    /// `name`, let into the gated repositories `let_into`.
    pub fn accepting(self, token: &str, name: &str, let_into: &[&str]) -> Self {
        self.with_account(token, name, let_into, None)
    }

    /// The same, for a token whose permissions were chosen one by one, among
    /// which reading gated repositories, or not.
    pub fn accepting_fine_grained(
        self,
        token: &str,
        name: &str,
        let_into: &[&str],
        reads_gated: bool,
    ) -> Self {
        self.with_account(token, name, let_into, Some(reads_gated))
    }

    fn with_account(
        self,
        token: &str,
        name: &str,
        let_into: &[&str],
        fine_grained: Option<bool>,
    ) -> Self {
        self.state().accounts.push(Account {
            token: token.to_owned(),
            name: name.to_owned(),
            let_into: let_into.iter().map(|id| (*id).to_owned()).collect(),
            fine_grained,
        });
        self
    }

    /// The same hub, which sends whoever downloads a file to the same path at
    /// `endpoint`, as the real one does to its storage servers.
    pub fn sending_downloads_to(self, endpoint: &str) -> Self {
        self.state().files_at = Some(endpoint.to_owned());
        self
    }

    /// The same hub, where the hub files `repository` under `task` (its
    /// `pipeline_tag`, such as "text-to-speech").
    pub fn filing(self, repository: &str, task: &str) -> Self {
        repository_mut(&mut self.state(), repository).pipeline_tag = Some(task.to_owned());
        self
    }

    /// The same hub, giving at most `count` repositories per page of a
    /// search, then a link to the next page.
    pub fn paging_models_by(self, count: usize) -> Self {
        self.state().models_per_page = count;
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

    /// The paths asked for with a token, oldest first, with the
    /// `Authorization` header sent.
    pub fn authorized(&self) -> Vec<(String, String)> {
        self.requests()
            .into_iter()
            .filter_map(|request| Some((request.path, request.authorization?)))
            .collect()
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

/// A file stored in Git, with nothing to serve.
fn plain(path: &str, size: u64) -> HostedFile {
    HostedFile {
        path: path.to_owned(),
        size,
        lfs_sha256: None,
        git_oid: "2".repeat(40),
        content: None,
        drops_at: None,
    }
}

/// The file of a catalogue, hosted with the checksum it has: in Git LFS
/// for a SHA-256, in Git itself for a Git blob id.
fn hosted(file: &ModelFile) -> HostedFile {
    let mut hosted = plain(file.name(), file.size_bytes());
    match file.checksum() {
        Checksum::Sha256(sha256) => hosted.lfs_sha256 = Some(sha256.as_hex().to_owned()),
        Checksum::GitBlobSha1(blob) => blob.as_hex().clone_into(&mut hosted.git_oid),
    }
    hosted
}

/// The files most repositories have besides their models.
fn noise_files() -> Vec<HostedFile> {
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
            state.repositories.push(Repository::gguf(id));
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
        ("GET", ["api", "whoami-v2"]) => tell_account(stream, request, state),
        ("GET", ["api", "models", owner, name, "auth-check"]) => {
            check_access(stream, request, &format!("{owner}/{name}"), state);
        }
        ("GET", ["api", "models"]) => list_models(stream, request, state),
        ("GET", ["api", "models", owner, name]) => {
            give_details(stream, request, &format!("{owner}/{name}"), state);
        }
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
/// those tagged with every `filter` and filed under `pipeline_tag` when given,
/// in the order they were given: the tests give them in the order the real
/// hub sorts them. As on the real hub, a page holds `limit` of them at
/// most, and a `Link` header leads to the next one, whose `cursor` is the
/// hub's own: here, how many results come before it. And each result has
/// its id and the fields `expand` asks for, no other.
fn list_models(stream: &mut TcpStream, request: &Request, state: &Mutex<State>) {
    let search = request.parameter("search").unwrap_or("").to_lowercase();
    let filters = request.parameters("filter");
    let pipeline_tag = request.parameter("pipeline_tag");
    let expand = request.parameters("expand");
    let skipped: usize = request
        .parameter("cursor")
        .map_or(0, |cursor| cursor.parse().unwrap());
    let state = state.lock().unwrap();
    let limit: usize = request
        .parameter("limit")
        .map_or(1000, |limit| limit.parse().unwrap())
        .min(state.models_per_page);
    let found: Vec<&Repository> = state
        .repositories
        .iter()
        .filter(|repository| {
            let tags = tags_of(repository);
            filters.iter().all(|tag| tags.iter().any(|t| t == tag))
        })
        .filter(|repository| {
            pipeline_tag.is_none_or(|wanted| repository.pipeline_tag.as_deref() == Some(wanted))
        })
        .filter(|repository| repository.id.to_lowercase().contains(&search))
        .collect();
    let items: Vec<Value> = found
        .iter()
        .skip(skipped)
        .take(limit)
        .map(|repository| model_json(repository, &expand))
        .collect();
    let next = skipped + items.len();
    let link = (next < found.len()).then(|| next_page_link(&state.endpoint, request, next));
    drop(state);
    let headers: Vec<(&str, String)> = link.into_iter().map(|link| ("Link", link)).collect();
    respond(stream, 200, &headers, json!(items).to_string().as_bytes());
}

/// The `Link` header to the page of `request` that starts after `next`
/// results.
fn next_page_link(endpoint: &str, request: &Request, next: usize) -> String {
    let mut query: Vec<String> = request
        .query
        .iter()
        .filter(|(key, _)| key != "cursor")
        .map(|(key, value)| format!("{}={}", encode(key), encode(value)))
        .collect();
    query.push(format!("cursor={next}"));
    format!(
        "<{endpoint}{}?{}>; rel=\"next\"",
        request.path,
        query.join("&")
    )
}

/// The tags the hub gives `repository`.
fn tags_of(repository: &Repository) -> Vec<String> {
    let mut tags = Vec::new();
    if repository.gguf {
        tags.push("gguf".to_owned());
    }
    if repository.safetensors {
        tags.push("safetensors".to_owned());
    }
    if let Some(pipeline_tag) = &repository.pipeline_tag {
        tags.push(pipeline_tag.clone());
    }
    if let Some(licence) = &repository.licence {
        tags.push(format!("license:{licence}"));
    }
    if let Some(original) = &repository.facts.quantized_from {
        tags.push(format!("base_model:{}", original.as_str()));
        tags.push(format!("base_model:quantized:{}", original.as_str()));
    }
    tags.push("region:us".to_owned());
    tags
}

/// A search result for `repository`: its id, and the fields `expand` names.
fn model_json(repository: &Repository, expand: &[&str]) -> Value {
    let mut model = json!({
        "_id": "0".repeat(24),
        "id": repository.id,
    });
    for field in expand {
        let value = match *field {
            "downloads" => json!(repository.downloads),
            "tags" => json!(tags_of(repository)),
            "gated" if repository.facts.gated => json!("manual"),
            "gated" => json!(false),
            "pipeline_tag" => match &repository.pipeline_tag {
                Some(pipeline_tag) => json!(pipeline_tag),
                None => continue,
            },
            "config" => config_json(&repository.facts.safetensors),
            "gguf" if repository.gguf => summary_json(&repository.facts.gguf),
            "baseModels" => match &repository.facts.quantized_from {
                Some(original) => json!({
                    "relation": "quantized",
                    "models": [{ "_id": "0".repeat(24), "id": original.as_str() }],
                }),
                None => continue,
            },
            "safetensors" => match &repository.facts.safetensors.tensor_types {
                Some(types) => {
                    // The hub counts the numbers of each type.
                    let count = repository.facts.safetensors.weight_count;
                    let each = count.unwrap_or(494_032_768) / types.len() as u64;
                    let parameters: serde_json::Map<String, Value> = types
                        .iter()
                        .map(|name| (name.clone(), json!(each)))
                        .collect();
                    json!({ "parameters": parameters, "total": each * types.len() as u64 })
                }
                None => continue,
            },
            "siblings" => {
                let names: Vec<Value> = repository
                    .files
                    .iter()
                    .map(|file| json!({ "rfilename": file.path }))
                    .collect();
                json!(names)
            }
            _ => continue,
        };
        model[*field] = value;
    }
    model
}

/// Facts that name an architecture and no more.
fn naming(architecture: &str) -> FormatFacts {
    FormatFacts {
        architecture: Some(architecture.to_owned()),
        ..FormatFacts::default()
    }
}

/// What the hub gives of a `config.json`, and of the tokenizer's beside it.
fn config_json(facts: &FormatFacts) -> Value {
    let Some(architecture) = &facts.architecture else {
        return json!({});
    };
    let mut config = json!({ "model_type": architecture });
    if let Some(class) = &facts.network_class {
        config["architectures"] = json!([class]);
    }
    if let Some(method) = &facts.quantization_method {
        config["quantization_config"] = json!({ "quant_method": method });
    }
    if let CatalogTemplate::Present(template) = &facts.chat_template {
        config["tokenizer_config"] = json!({
            "chat_template": template.source(),
            // Written one way or the other, depending on the tokenizer.
            "bos_token": template.bos_token(),
            "eos_token": { "__type": "AddedToken", "content": template.eos_token() },
        });
    }
    config
}

/// What the hub read in one of a repository's GGUF files.
fn summary_json(facts: &FormatFacts) -> Value {
    let mut summary = json!({ "total": 494_032_768 });
    if let Some(architecture) = &facts.architecture {
        summary["architecture"] = json!(architecture);
    }
    if let CatalogTemplate::Present(template) = &facts.chat_template {
        summary["chat_template"] = json!(template.source());
        summary["bos_token"] = json!(template.bos_token());
        summary["eos_token"] = json!(template.eos_token());
    }
    if let Some(described_bytes) = facts.described_bytes {
        summary["totalFileSize"] = json!(described_bytes);
    }
    summary
}

/// `GET /api/models/{id}`: what a search gives of the repository, with the
/// fields `expand` names.
fn give_details(stream: &mut TcpStream, request: &Request, id: &str, state: &Mutex<State>) {
    let state = state.lock().unwrap();
    let found = state.repositories.iter().find(|r| r.id == id);
    let details = found.map(|repository| model_json(repository, &request.parameters("expand")));
    drop(state);
    match details {
        Some(details) => respond_json(stream, 200, &details),
        None => unauthorized(stream),
    }
}

/// A refusal: its status, the hub's error code when it gives one, and its
/// message.
type Refusal = (u16, Option<&'static str>, &'static str);

/// Whether the hub lets whoever sent `request` read the files of
/// `repository`, as the real hub answered on 2026-12-24 for the first two
/// refusals, and as its own Python client expects for the others.
fn refusal(state: &State, repository: &Repository, request: &Request) -> Option<Refusal> {
    if !repository.facts.gated {
        // Even with a token it does not know.
        return None;
    }
    let Some(account) = account_of(state, request) else {
        return Some((
            401,
            Some("GatedRepo"),
            "Access to this model is restricted.",
        ));
    };
    if account.fine_grained == Some(false) {
        return Some((
            403,
            None,
            "Please enable access to public gated repositories in your fine-grained token settings.",
        ));
    }
    if !account.let_into.contains(&repository.id) {
        return Some((
            403,
            Some("GatedRepo"),
            "Access to this model is restricted and you are not in the authorized list.",
        ));
    }
    None
}

/// The account whose token `request` carries, if the hub accepts it.
fn account_of<'a>(state: &'a State, request: &Request) -> Option<&'a Account> {
    let sent = request.authorization.as_deref()?.strip_prefix("Bearer ")?;
    state.accounts.iter().find(|account| account.token == sent)
}

/// `GET /api/whoami-v2`: the account of the token sent, with fields LibrIA
/// has no use for, as on the real hub.
fn tell_account(stream: &mut TcpStream, request: &Request, state: &Mutex<State>) {
    let account = account_of(&state.lock().unwrap(), request).cloned();
    let Some(account) = account else {
        return unauthorized(stream);
    };
    let mut token = json!({
        "displayName": "LibrIA",
        "role": if account.fine_grained.is_some() { "fineGrained" } else { "read" },
        "createdAt": "2026-12-24T10:00:00.000Z",
    });
    if let Some(reads_gated) = account.fine_grained {
        token["fineGrained"] = json!({ "scoped": [], "global": [] });
        if reads_gated {
            token["fineGrained"]["canReadGatedRepos"] = json!(true);
        }
    }
    let told = json!({
        "type": "user",
        "id": "0".repeat(24),
        "name": account.name,
        "fullname": "Someone",
        "email": "someone@example.org",
        "orgs": [],
        "auth": { "type": "access_token", "accessToken": token },
    });
    respond_json(stream, 200, &told);
}

/// `GET /api/models/{id}/auth-check`: whether the files of the repository
/// may be downloaded, without downloading any.
fn check_access(stream: &mut TcpStream, request: &Request, id: &str, state: &Mutex<State>) {
    let state = state.lock().unwrap();
    let Some(repository) = state.repositories.iter().find(|r| r.id == id) else {
        drop(state);
        return unauthorized(stream);
    };
    let refused = refusal(&state, repository, request);
    drop(state);
    match refused {
        Some(refusal) => refuse(stream, refusal),
        None => respond(stream, 200, &[], b"OK"),
    }
}

/// `GET /api/models/{id}/tree/main`: the repository's files, and the
/// folders they are in. Only the top level without `recursive=true`. A
/// repository the hub does not have gets 401, as on the real hub without a
/// token. The SHA-256 of a gated one's files is masked for who may not read
/// them.
fn list_tree(stream: &mut TcpStream, request: &Request, id: &str, state: &Mutex<State>) {
    let recursive = request.parameter("recursive") == Some("true");
    let state = state.lock().unwrap();
    let Some(repository) = state.repositories.iter().find(|r| r.id == id) else {
        drop(state);
        return unauthorized(stream);
    };
    let masked = refusal(&state, repository, request).is_some();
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
            "oid": file.git_oid,
            "size": file.size,
            "path": file.path,
        });
        if let Some(sha256) = &file.lfs_sha256 {
            let sha256 = if masked {
                "*".repeat(64)
            } else {
                sha256.clone()
            };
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
    let Some(position) = state.repositories.iter().position(|r| r.id == id) else {
        drop(state);
        return unauthorized(stream);
    };
    if let Some(refused) = refusal(&state, &state.repositories[position], request) {
        drop(state);
        return refuse(stream, refused);
    }
    if let Some(endpoint) = state.files_at.as_ref().filter(|_| !head) {
        let location = format!("{endpoint}{}", request.path);
        drop(state);
        return respond(stream, 302, &[("Location", location)], b"");
    }
    let repository = &mut state.repositories[position];
    let Some(file) = repository.files.iter_mut().find(|f| f.path == path) else {
        drop(state);
        return not_found(stream, "Entry not found");
    };
    let Some(content) = file.content.clone() else {
        drop(state);
        return not_found(stream, "Entry not found");
    };
    // The hub tags a file with its checksum: the SHA-256 of one in Git LFS,
    // the blob id of one in Git.
    let etag = file
        .lfs_sha256
        .clone()
        .unwrap_or_else(|| file.git_oid.clone());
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
        ("ETag", format!("\"{etag}\"")),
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

/// The hub's answer to a missing or private repository, or to a token it
/// does not accept.
fn unauthorized(stream: &mut TcpStream) {
    refuse(stream, (401, None, "Invalid username or password."));
}

fn refuse(stream: &mut TcpStream, (status, error_code, message): Refusal) {
    let mut headers = vec![("X-Error-Message", message.to_owned())];
    if let Some(code) = error_code {
        headers.push(("X-Error-Code", code.to_owned()));
    }
    respond(
        stream,
        status,
        &headers,
        json!({ "error": message }).to_string().as_bytes(),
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
        302 => "Found",
        401 => "Unauthorized",
        403 => "Forbidden",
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

/// `text` with every byte but letters, digits and `-._~` as a `%XX`
/// escape, as a query parameter is written.
fn encode(text: &str) -> String {
    text.bytes()
        .map(|byte| match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                char::from(byte).to_string()
            }
            _ => format!("%{byte:02X}"),
        })
        .collect()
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
