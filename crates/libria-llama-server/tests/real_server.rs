//! The adapter with the real llama-server and a real model: the
//! `InferenceEngine` contract, the very rules the fake server and the other
//! engines follow, and what the adapter relies on in the pinned build.
//!
//! Ignored by default: they need the engine `just fetch-engine` installs,
//! and a GGUF chat model whose path is in LIBRIA_TEST_MODEL. Run them with
//! `just test-model`. LIBRIA_TEST_ENGINE names another variant installed,
//! such as `cpu`.

#![cfg(any(target_os = "linux", windows))]
// Clippy treats only `#[test]` functions as test code, not the helpers
// below; but this whole file is tests, where failing loudly is the point.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom, Write};
use std::num::NonZeroU32;
use std::path::{Path, PathBuf};

use libria_application::contract::engine_description as rules;
use libria_application::contract::inference_engine::{CONTEXT_WINDOW_TOKENS, EngineBench};
use libria_application::ports::{EngineDescription, InferenceEngine, InferenceError};
use libria_domain::{ChatTemplate, ModelDescriptor, ModelFormat};
use libria_llama_server::{
    LlamaServerDescription, LlamaServerEngine, LlamaServerSettings, ServerProgram,
};
use tempfile::TempDir;

/// The engine `just fetch-engine` installed. When there is none, a program
/// that is refused: the rules that need no engine still hold.
fn program() -> ServerProgram {
    let variant = std::env::var("LIBRIA_TEST_ENGINE").unwrap_or_else(|_| "vulkan".to_owned());
    let platform = format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH);
    let folder = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../engines/installed")
        .join(platform);
    let checksum = folder.join(format!("{variant}.sha256"));
    let executable = format!("llama-server{}", std::env::consts::EXE_SUFFIX);
    ServerProgram {
        executable: folder.join(variant).join(executable),
        checksum: fs::read_to_string(checksum)
            .unwrap_or_default()
            .trim()
            .to_owned(),
    }
}

fn model_path() -> PathBuf {
    std::env::var_os("LIBRIA_TEST_MODEL")
        .expect("LIBRIA_TEST_MODEL must hold the path of a GGUF chat model")
        .into()
}

fn gguf(path: impl Into<PathBuf>) -> ModelDescriptor {
    ModelDescriptor::new("Test model", path, ModelFormat::Gguf).unwrap()
}

/// Engines with a small context window, and model files in a temporary
/// folder of their own.
struct RealBench {
    folder: TempDir,
}

impl RealBench {
    fn new() -> Self {
        Self {
            folder: TempDir::new_in(env!("CARGO_TARGET_TMPDIR")).unwrap(),
        }
    }
}

impl EngineBench for RealBench {
    type Engine = LlamaServerEngine;

    fn engine(&mut self) -> LlamaServerEngine {
        let settings = LlamaServerSettings {
            context_size: NonZeroU32::new(CONTEXT_WINDOW_TOKENS).unwrap(),
            ..LlamaServerSettings::default()
        };
        LlamaServerEngine::new(program(), settings)
    }

    fn chat_model(&mut self) -> ModelDescriptor {
        gguf(model_path())
    }

    fn missing_model(&mut self) -> ModelDescriptor {
        gguf(self.folder.path().join("missing.gguf"))
    }

    fn damaged_model(&mut self) -> ModelDescriptor {
        // A GGUF signature followed by a version that does not exist.
        let path = self.folder.path().join("damaged.gguf");
        fs::write(&path, b"GGUF\0\0\0\0").unwrap();
        gguf(path)
    }

    fn foreign_model(&mut self) -> ModelDescriptor {
        ModelDescriptor::new("Folder", self.folder.path(), ModelFormat::Safetensors).unwrap()
    }
}

libria_application::inference_engine_contract!(
    RealBench::new,
    chat_model_rules: [
        #[ignore = "needs a real model: set LIBRIA_TEST_MODEL, then run `just test-model`"]
    ],
);

#[test]
#[ignore = "needs the engine: run `just fetch-engine`, then `just test-model`"]
fn the_engine_is_installed_and_describes_itself_as_the_contract_says() {
    let description = LlamaServerDescription::new(program());

    for rule in [
        rules::the_abilities_are_those_of_the_engine_s_format,
        rules::the_abilities_name_the_engine,
        rules::no_architecture_is_both_a_chat_model_s_and_not,
        rules::the_engine_reads_some_tensor_type,
        rules::a_chatml_template_is_accepted,
        rules::a_template_that_refuses_every_conversation_is_refused,
    ] {
        rule(&description, ModelFormat::Gguf);
    }
}

#[test]
#[ignore = "needs the engine: run `just fetch-engine`, then `just test-model`"]
fn templates_are_judged_by_what_they_do_not_by_the_formats_they_look_like() {
    let description = LlamaServerDescription::new(program());
    let accepts = |source: &str| description.accepts_chat_template(&ChatTemplate::new(source));

    // The marks of Gemma 4, which libria-llama's fixed list lacks.
    assert!(accepts(
        "{% for message in messages %}<|turn>{{ message.role }}\n\
         {{ message.content }}<turn|>{% endfor %}"
    ));
    assert!(!accepts(
        "{% for message in messages %}{{ message.content }}"
    ));
}

#[test]
#[ignore = "needs a real model: set LIBRIA_TEST_MODEL, then run `just test-model`"]
fn a_model_whose_template_cannot_be_applied_is_refused_for_it() {
    let mut bench = RealBench::new();
    let path = bench.folder.path().join("broken-template.gguf");
    fs::copy(model_path(), &path).unwrap();
    break_the_template(&path);

    let refused = bench.engine().load_model(&gguf(path));

    // Found in the server's log, whose words may change with a build.
    assert_eq!(refused, Err(InferenceError::UnsupportedChatTemplate));
}

/// Makes the first statement of a model's chat template, `{% … %}`, one no
/// template engine can read, without changing the length of anything.
fn break_the_template(path: &Path) {
    let mut file = File::options().read(true).write(true).open(path).unwrap();
    let mut header = Vec::new();
    Read::by_ref(&mut file)
        .take(64 << 20)
        .read_to_end(&mut header)
        .unwrap();
    let find = |from: usize, text: &[u8]| {
        let found = header[from..].windows(text.len()).position(|w| w == text);
        from + found.expect("the model has no chat template")
    };
    let statement = find(find(0, b"tokenizer.chat_template"), b"{%");
    file.seek(SeekFrom::Start(statement as u64)).unwrap();
    file.write_all(b"{{").unwrap();
}
