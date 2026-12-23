//! The adapter with the real llama-server and a real model that thinks
//! before it answers: what the pinned build does with its reasoning.
//!
//! Ignored by default: it needs the engine `just fetch-engine` installs,
//! and a GGUF model that thinks, whose path is in
//! LIBRIA_TEST_THINKING_MODEL. Run it with `just test-thinking`.

#![cfg(any(target_os = "linux", windows))]
// Clippy treats only `#[test]` functions as test code, not the helpers
// below; but this whole file is tests, where failing loudly is the point.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::Path;

use libria_application::contract::thinking_model;
use libria_application::fakes::FakeSystemMemory;
use libria_application::ports::InferenceEngine;
use libria_domain::{ModelDescriptor, ModelFormat};
use libria_llama_server::{LlamaServerEngine, LlamaServerSettings, ServerProgram};

#[test]
#[ignore = "needs a real model that thinks: set LIBRIA_TEST_THINKING_MODEL, then run `just test-thinking`"]
fn a_real_model_that_thinks_follows_the_contract() {
    let model = std::env::var_os("LIBRIA_TEST_THINKING_MODEL")
        .expect("LIBRIA_TEST_THINKING_MODEL must hold the path of a GGUF model that thinks");
    let variant = std::env::var("LIBRIA_ENGINE");
    let variant = variant.as_deref().unwrap_or(ServerProgram::DEFAULT_VARIANT);
    let engines = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../engines/installed");
    let mut engine = LlamaServerEngine::new(
        ServerProgram::installed(&engines, variant).unwrap(),
        LlamaServerSettings::default(),
        Box::new(FakeSystemMemory::with_available(u64::MAX)),
    );
    engine
        .load_model(&ModelDescriptor::new("Thinker", model, ModelFormat::Gguf).unwrap())
        .unwrap();
    println!("{:?}", engine.thinking_controls());

    thinking_model::every_rule(&mut engine);
}
