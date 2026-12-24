//! The adapter with the real llama-server and a real model: the
//! `InferenceEngine` contract, the very rules the fake server and the other
//! engines follow, and what the adapter relies on in the pinned build.
//!
//! Ignored by default: they need the engine `just fetch-engine` installs,
//! and a GGUF chat model whose path is in LIBRIA_TEST_MODEL. Run them with
//! `just test-model`. LIBRIA_ENGINE names another variant installed, such
//! as `cpu`.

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
use libria_application::fakes::FakeSystemMemory;
use libria_application::ports::{EngineDescription, InferenceEngine, InferenceError};
use libria_domain::{
    ChatTemplate, MemoryShortage, ModelDescriptor, ModelFormat, Reason, SHORTEST_CONTEXT,
};
use libria_llama_server::{
    LlamaServerDescription, LlamaServerEngine, LlamaServerSettings, ServerProgram,
};
use tempfile::TempDir;

/// The engine `just fetch-engine` installed. When there is none, a program
/// that is refused: the rules that need no engine still hold.
fn program() -> ServerProgram {
    let variant = std::env::var("LIBRIA_ENGINE");
    let variant = variant.as_deref().unwrap_or(ServerProgram::DEFAULT_VARIANT);
    let engines = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../engines/installed");
    ServerProgram::installed(&engines, variant).unwrap_or_else(|_| ServerProgram {
        executable: engines.join("llama-server"),
        checksum: String::new(),
    })
}

fn model_path() -> PathBuf {
    std::env::var_os("LIBRIA_TEST_MODEL")
        .expect("LIBRIA_TEST_MODEL must hold the path of a GGUF chat model")
        .into()
}

fn engine_with_memory(
    settings: LlamaServerSettings,
    memory: FakeSystemMemory,
) -> LlamaServerEngine {
    LlamaServerEngine::new(program(), settings, Box::new(memory))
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
            context_size: NonZeroU32::new(CONTEXT_WINDOW_TOKENS),
            ..LlamaServerSettings::default()
        };
        engine_with_memory(settings, FakeSystemMemory::with_available(u64::MAX))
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
    let accepts =
        |source: &str| description.accepts_chat_template(&ChatTemplate::new(source)) == Some(true);

    // The marks of Gemma 4, which llama.cpp's fixed list of layouts lacks.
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
    let Err(InferenceError::Unusable { reason, details }) = refused else {
        panic!("{refused:?}");
    };
    assert_eq!(reason, Reason::UnsupportedChatTemplate);
    assert_told(details, "chat template");
}

/// What the server said is there for a bug report, without the user's
/// folders.
fn assert_told(details: Option<String>, what: &str) {
    let details = details.expect("no details");
    assert!(details.contains(what), "{details}");
    assert!(details.contains("llama.cpp b"), "{details}");
    assert!(!details.contains(env!("CARGO_TARGET_TMPDIR")), "{details}");
}

#[test]
#[ignore = "needs a real model: set LIBRIA_TEST_MODEL, then run `just test-model`"]
fn a_model_cut_short_is_refused_as_damaged_by_our_check_or_by_the_server_s() {
    let mut bench = RealBench::new();
    let path = bench.folder.path().join("cut.gguf");
    fs::copy(model_path(), &path).unwrap();
    let whole = fs::metadata(&path).unwrap().len();
    let cut_at = |length: u64| {
        let file = File::options().write(true).open(&path).unwrap();
        file.set_len(length).unwrap();
    };

    // In the middle of the last tensor: only the server can tell.
    cut_at(whole - 32);
    let by_the_server = bench.engine().load_model(&gguf(&path));
    cut_at(whole / 2);
    let by_us = bench.engine().load_model(&gguf(&path));

    let Err(InferenceError::Unusable { reason, details }) = by_the_server else {
        panic!("{by_the_server:?}");
    };
    assert_eq!(reason, Reason::DamagedFile);
    assert_told(details, "corrupted or incomplete");
    assert_eq!(by_us, Err(Reason::DamagedFile.into()));
}

#[test]
#[ignore = "needs a real model: set LIBRIA_TEST_MODEL, then run `just test-model`"]
fn a_model_that_lacks_a_tensor_is_refused_as_incomplete() {
    let mut bench = RealBench::new();
    let path = bench.folder.path().join("lacking.gguf");
    fs::copy(model_path(), &path).unwrap();
    overwrite(&path, b"blk.1.attn_q.weight", b"blk.1.attn_z");

    let refused = bench.engine().load_model(&gguf(&path));

    let Err(InferenceError::Unusable { reason, details }) = refused else {
        panic!("{refused:?}");
    };
    assert_eq!(reason, Reason::MissingFiles(None));
    assert_told(details, "blk.1.attn_q.weight");
}

#[test]
#[ignore = "needs a real model: set LIBRIA_TEST_MODEL, then run `just test-model`"]
fn weights_of_a_type_the_engine_does_not_know_are_refused_before_it_starts() {
    let mut bench = RealBench::new();
    let path = bench.folder.path().join("exotic.gguf");
    fs::copy(model_path(), &path).unwrap();
    // After the name: the number of dimensions, two of 8 bytes, the type.
    let name = find(&path, b"blk.1.attn_q.weight");
    write_at(&path, name + 19 + 4 + 16, &145u32.to_le_bytes());

    let refused = bench.engine().load_model(&gguf(&path));

    assert_eq!(
        refused,
        Err(Reason::UnknownTensorType("145".to_owned()).into())
    );
}

#[test]
#[ignore = "needs a real model: set LIBRIA_TEST_MODEL, then run `just test-model`"]
fn a_model_the_computer_s_memory_cannot_hold_may_fit_in_its_graphics_card_s() {
    let memory = || FakeSystemMemory::with_available(1);
    let settings = LlamaServerSettings::default();
    let model = gguf(model_path());

    let checked = engine_with_memory(settings, memory()).check_model(&model, 0);

    match checked {
        // This machine has a graphics card of its own memory, with room.
        Ok(()) => {}
        // It has none, or one that is full: its memory was counted.
        Err(InferenceError::Unusable {
            reason:
                Reason::TooLarge(Some(MemoryShortage {
                    needed_bytes,
                    available_bytes,
                })),
            details: None,
        }) => assert!((1..needed_bytes).contains(&available_bytes)),
        other => panic!("{other:?}"),
    }
}

#[test]
#[ignore = "needs a real model: set LIBRIA_TEST_MODEL, then run `just test-model`"]
fn the_window_left_to_the_server_is_all_the_model_was_trained_for_when_it_fits() {
    const GIB: u64 = 1024 * 1024 * 1024;
    let plenty = FakeSystemMemory::with_available(12 * GIB).out_of(16 * GIB);
    // Nothing left beside the margin and the conversations set aside.
    let little = FakeSystemMemory::with_available(3 * GIB).out_of(16 * GIB);
    let window_with = |memory: FakeSystemMemory| {
        let mut engine = engine_with_memory(LlamaServerSettings::default(), memory);
        engine.load_model(&gguf(model_path())).unwrap();
        engine.settings().unwrap()
    };

    let longest = window_with(plenty);
    let shortest = window_with(little);

    assert_eq!(Some(longest.context_tokens), longest.trained_tokens);
    assert_eq!(longest.sampling.len(), 4, "{longest:?}");
    // How much a small model lacks depends on this machine's own cards.
    assert!((SHORTEST_CONTEXT..=longest.context_tokens).contains(&shortest.context_tokens));
}

/// Where `text` first is in the header of the file at `path`.
fn find(path: &Path, text: &[u8]) -> u64 {
    let mut header = Vec::new();
    let file = File::open(path).unwrap();
    file.take(64 << 20).read_to_end(&mut header).unwrap();
    let found = header.windows(text.len()).position(|w| w == text);
    found.expect("the model lacks it") as u64
}

fn write_at(path: &Path, position: u64, bytes: &[u8]) {
    let mut file = File::options().write(true).open(path).unwrap();
    file.seek(SeekFrom::Start(position)).unwrap();
    file.write_all(bytes).unwrap();
}

/// Writes `new` over the start of the first `old` in the header.
fn overwrite(path: &Path, old: &[u8], new: &[u8]) {
    write_at(path, find(path, old), new);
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
