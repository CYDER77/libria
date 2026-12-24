//! What the tests of the adapter share: the fake server installed as the
//! real one is, and models with a script and a journal.

// Each test program uses only some of it.
#![allow(dead_code, clippy::unwrap_used, clippy::expect_used)]

use std::fs;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use libria_application::fakes::FakeSystemMemory;
use libria_application::ports::{
    InferenceEngine, InferenceError, NextStep, StopReason, SystemMemory,
};
use libria_domain::{GenerationParams, Message, ModelDescriptor, ModelFormat, ReplyPart, Role};
use libria_gguf::test_support::GgufBytes;
use libria_llama_server::{LlamaServerEngine, LlamaServerSettings, ServerProgram};
use serde_json::Value;
use sha2::{Digest, Sha256};
use tempfile::TempDir;

/// The fake server, installed in a folder of its own, beside the models.
pub struct FakeInstall {
    root: TempDir,
}

impl FakeInstall {
    pub fn new() -> Self {
        // In cargo's folder: the system's temporary folder may be on another
        // disk, where a program cannot be linked, or allow none to run.
        let root = TempDir::new_in(env!("CARGO_TARGET_TMPDIR")).unwrap();
        let install = Self { root };
        fs::create_dir(install.engine_folder()).unwrap();
        // A link, not a copy: a program just written may still be open in
        // another test's child, and then cannot be run.
        let executable = install.executable();
        fs::hard_link(env!("CARGO_BIN_EXE_fake-llama-server"), &executable).unwrap();
        let name = executable.file_name().unwrap().to_str().unwrap();
        let checksum = sha256(&fs::read(&executable).unwrap());
        fs::write(install.list(), format!("{checksum}  {name}\n")).unwrap();
        install
    }

    pub fn engine_folder(&self) -> PathBuf {
        self.root.path().join("engine")
    }

    fn executable(&self) -> PathBuf {
        let name = format!("llama-server{}", std::env::consts::EXE_SUFFIX);
        self.engine_folder().join(name)
    }

    fn list(&self) -> PathBuf {
        self.engine_folder().join("SHA256SUMS")
    }

    pub fn program(&self) -> ServerProgram {
        ServerProgram {
            executable: self.executable(),
            checksum: sha256(&fs::read(self.list()).unwrap()),
        }
    }

    /// An engine on a computer with plenty of memory.
    pub fn engine(&self, settings: LlamaServerSettings) -> LlamaServerEngine {
        self.engine_with_memory(settings, FakeSystemMemory::with_available(u64::MAX))
    }

    pub fn engine_with_memory(
        &self,
        settings: LlamaServerSettings,
        memory: impl SystemMemory + Send + 'static,
    ) -> LlamaServerEngine {
        LlamaServerEngine::new(self.program(), settings, Box::new(memory))
    }

    /// Has the fake server list `devices`, as lines of the real one. To be
    /// called before the engine is made: the list is one of its files.
    pub fn with_devices(self, devices: &str) -> Self {
        fs::write(self.engine_folder().join("devices.txt"), devices).unwrap();
        let line = format!("{}  devices.txt\n", sha256(devices.as_bytes()));
        let list = fs::read_to_string(self.list()).unwrap() + &line;
        fs::write(self.list(), list).unwrap();
        self
    }

    /// Where the file `name` of a model goes.
    pub fn model_path(&self, name: &str) -> PathBuf {
        // A space and an accent, as in many a user's folder.
        let folder = self.root.path().join("mes modèles");
        fs::create_dir_all(&folder).unwrap();
        folder.join(name)
    }

    /// A model the fake server runs as the tiny model.
    pub fn model(&self) -> ScriptedModel {
        self.model_named("tiny.gguf")
    }

    /// The same, in a file of this name.
    pub fn model_named(&self, name: &str) -> ScriptedModel {
        self.model_with_template(name, "{{ messages }}")
    }

    /// The same, with this chat template in its header.
    pub fn model_with_template(&self, name: &str, template: &str) -> ScriptedModel {
        self.model_saying(name, template, GgufBytes::default())
    }

    /// The same, whose header says all that `header` does too.
    pub fn model_saying(&self, name: &str, template: &str, header: GgufBytes) -> ScriptedModel {
        let path = self.model_path(name);
        let header = header
            .text("general.architecture", "qwen2")
            .text("tokenizer.chat_template", template)
            .tensor("token_embd.weight")
            .tensor("blk.0.attn_q.weight");
        fs::write(&path, header.build_file()).unwrap();
        ScriptedModel { path }
    }

    /// A model with which the fake server follows `script`.
    pub fn model_with(&self, script: &Value) -> ScriptedModel {
        self.model().following(script)
    }
}

/// A model of the fake server.
pub struct ScriptedModel {
    path: PathBuf,
}

impl ScriptedModel {
    /// The same model, with which the fake server follows `script`.
    pub fn following(self, script: &Value) -> Self {
        fs::write(self.beside("script.json"), script.to_string()).unwrap();
        self
    }

    pub fn descriptor(&self) -> ModelDescriptor {
        ModelDescriptor::new("Tiny", &self.path, ModelFormat::Gguf).unwrap()
    }

    fn beside(&self, extension: &str) -> PathBuf {
        let mut path = self.path.clone().into_os_string();
        path.push(".");
        path.push(extension);
        path.into()
    }

    /// What the server wrote: one value per thing that happened.
    pub fn journal(&self) -> Vec<Value> {
        let text = fs::read_to_string(self.beside("journal")).unwrap_or_default();
        text.lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect()
    }

    /// How each server of this model was started, oldest first.
    pub fn starts(&self) -> Vec<Value> {
        self.noted("started")
    }

    /// The bodies of the chat requests, oldest first.
    pub fn requests(&self) -> Vec<Value> {
        self.requests_to("/v1/chat/completions")
    }

    /// The bodies of the requests to `path`, oldest first.
    pub fn requests_to(&self, path: &str) -> Vec<Value> {
        let requests = self.noted("request");
        let to_path = requests.into_iter().filter(|r| r["path"] == path);
        to_path.map(|r| r["body"].clone()).collect()
    }

    fn noted(&self, key: &str) -> Vec<Value> {
        let journal = self.journal();
        journal.iter().filter_map(|n| n.get(key).cloned()).collect()
    }

    /// The process of the last server started.
    pub fn pid(&self) -> u64 {
        self.starts().last().unwrap()["pid"].as_u64().unwrap()
    }
}

pub fn sha256(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// Settings that make a test of a server that hangs last a moment.
pub fn impatient() -> LlamaServerSettings {
    LlamaServerSettings {
        silence_timeout: Duration::from_millis(400),
        stop_timeout: Duration::from_millis(400),
        ..LlamaServerSettings::default()
    }
}

pub fn question(text: &str) -> [Message; 1] {
    [Message::new(Role::User, text).unwrap()]
}

/// The reply to a question, and the pieces its answer came in.
pub fn ask(engine: &mut LlamaServerEngine) -> (Result<StopReason, InferenceError>, Vec<String>) {
    let (outcome, pieces) = reply_to(
        engine,
        &question("Bonjour !"),
        GenerationParams::default(),
        |_| NextStep::GoOn,
    );
    let answer = pieces.into_iter().filter(|(p, _)| *p == ReplyPart::Answer);
    (outcome, answer.map(|(_, text)| text).collect())
}

/// A piece of a reply, with the part it belongs to.
pub type Piece = (ReplyPart, String);

/// The reply to `messages`, and every piece it came in. `next` says what
/// to do after each part.
pub fn reply_to(
    engine: &mut LlamaServerEngine,
    messages: &[Message],
    params: GenerationParams,
    mut next: impl FnMut(ReplyPart) -> NextStep,
) -> (Result<StopReason, InferenceError>, Vec<Piece>) {
    let mut pieces = Vec::new();
    let outcome = engine.generate(messages, params, &mut |part, text| {
        pieces.push((part, text.to_owned()));
        next(part)
    });
    (outcome, pieces)
}

/// Whether a process of this number runs (one that has ended but that its
/// parent has not looked at does not).
#[cfg(target_os = "linux")]
pub fn runs(pid: u64) -> bool {
    let Ok(stat) = fs::read_to_string(format!("/proc/{pid}/stat")) else {
        return false;
    };
    // "123 (name) S ...": the state follows the name.
    let state = stat.rsplit(')').next().unwrap().trim_start().chars().next();
    state != Some('Z') && state != Some('X')
}

/// Waits until `condition` holds, or fails after a while.
pub fn eventually(what: &str, condition: impl Fn() -> bool) {
    let started = Instant::now();
    while !condition() {
        assert!(started.elapsed() < Duration::from_secs(10), "never: {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}
