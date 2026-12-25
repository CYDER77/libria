//! The adapter with a real safetensors model that thinks before it answers,
//! such as DeepSeek-R1-Distill-Qwen-1.5B.
//!
//! Ignored by default: the model's folder is read from
//! LIBRIA_TEST_SAFETENSORS_THINKING_MODEL. Run it with `just test-thinking`.

// Clippy treats only `#[test]` functions as test code, not the helpers
// below; but this whole file is tests, where failing loudly is the point.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use libria_application::contract::thinking_model;
use libria_application::fakes::{FakeClock, FakeSystemMemory};
use libria_application::ports::InferenceEngine;
use libria_candle::{CandleEngine, CandleSettings};
use libria_domain::{ModelDescriptor, ModelFormat};

#[test]
#[ignore = "needs a real model that thinks: set LIBRIA_TEST_SAFETENSORS_THINKING_MODEL, then run `just test-thinking`"]
fn a_real_model_that_thinks_follows_the_contract() {
    let folder = std::env::var_os("LIBRIA_TEST_SAFETENSORS_THINKING_MODEL").expect(
        "LIBRIA_TEST_SAFETENSORS_THINKING_MODEL must hold the path of a thinking model's folder",
    );
    let memory = FakeSystemMemory::with_available(u64::MAX);
    let mut engine = CandleEngine::new(
        CandleSettings::default(),
        Box::new(memory),
        Box::new(FakeClock::default()),
    );
    let model = ModelDescriptor::new("Thinker", folder, ModelFormat::Safetensors).unwrap();
    engine.load_model(&model).unwrap();

    thinking_model::every_rule(&mut engine);
}
