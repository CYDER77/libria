//! The `InferenceEngine` contract, run against llama.cpp: the very rules
//! the fake engine and the engine registry follow.
//!
//! The rules that need a chat model are ignored by default because they
//! need a GGUF file: set LIBRIA_TEST_MODEL to its path and run
//! `just test-model` (README.md suggests a small model).

// Clippy treats only `#[test]` functions as test code, not the helpers
// below; but this whole file is tests, where failing loudly is the point.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::fs;
use std::num::NonZeroU32;
use std::path::PathBuf;

use libria_application::contract::inference_engine::{CONTEXT_WINDOW_TOKENS, EngineBench};
use libria_domain::{ModelDescriptor, ModelFormat};
use libria_llama::{LlamaEngine, LlamaSettings};
use tempfile::TempDir;

/// Engines with a small context window, and model files in a temporary
/// folder of their own, removed when the bench is dropped.
struct LlamaBench {
    folder: TempDir,
}

impl LlamaBench {
    fn new() -> Self {
        Self {
            folder: TempDir::new().unwrap(),
        }
    }

    fn gguf(path: impl Into<PathBuf>) -> ModelDescriptor {
        ModelDescriptor::new("Test model", path, ModelFormat::Gguf).unwrap()
    }
}

impl EngineBench for LlamaBench {
    type Engine = LlamaEngine;

    fn engine(&mut self) -> LlamaEngine {
        LlamaEngine::new(LlamaSettings {
            context_size: NonZeroU32::new(CONTEXT_WINDOW_TOKENS).unwrap(),
            ..LlamaSettings::default()
        })
    }

    fn chat_model(&mut self) -> ModelDescriptor {
        let path = std::env::var_os("LIBRIA_TEST_MODEL")
            .expect("LIBRIA_TEST_MODEL must hold the path of a GGUF chat model");
        Self::gguf(path)
    }

    fn missing_model(&mut self) -> ModelDescriptor {
        Self::gguf(self.folder.path().join("missing.gguf"))
    }

    fn damaged_model(&mut self) -> ModelDescriptor {
        // A GGUF signature followed by a version that does not exist.
        let path = self.folder.path().join("damaged.gguf");
        fs::write(&path, b"GGUF\0\0\0\0").unwrap();
        Self::gguf(path)
    }

    fn foreign_model(&mut self) -> ModelDescriptor {
        ModelDescriptor::new("Folder", self.folder.path(), ModelFormat::Safetensors).unwrap()
    }
}

libria_application::inference_engine_contract!(
    LlamaBench::new,
    chat_model_rules: [
        #[ignore = "needs a real model: set LIBRIA_TEST_MODEL, then run `just test-model`"]
    ],
);
