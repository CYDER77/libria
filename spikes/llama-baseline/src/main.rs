//! Baseline for ADR 0001: the same model as GGUF Q4_K_M through LibrIA's
//! llama.cpp engine. Usage: llama-baseline <model.gguf> [threads]
use std::num::NonZeroU32;
use std::ops::ControlFlow;
use std::time::Instant;

use anyhow::{Context, Result};
use libria_application::ports::InferenceEngine;
use libria_domain::{GenerationParams, MaxTokens, Message, ModelDescriptor, ModelFormat, Role};
use libria_llama::{LlamaEngine, LlamaSettings};

fn rss_mib(key: &str) -> u64 {
    std::fs::read_to_string("/proc/self/status").ok()
        .and_then(|s| s.lines().find(|l| l.starts_with(key)).and_then(|l| l.split_whitespace().nth(1)).and_then(|kb| kb.parse::<u64>().ok()))
        .map(|kb| kb / 1024).unwrap_or(0)
}

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().collect();
    let path = args.get(1).context("usage: llama-baseline <model.gguf> [threads]")?;
    let threads: u32 = args.get(2).and_then(|t| t.parse().ok()).unwrap_or(12);
    let mut engine = LlamaEngine::new(LlamaSettings {
        gpu_layers: 0,
        threads: NonZeroU32::new(threads).context("threads")?,
        ..LlamaSettings::default()
    });
    let t = Instant::now();
    engine.load_model(&ModelDescriptor::new("baseline", path, ModelFormat::Gguf)?)?;
    eprintln!("load={} ms rss_after_load={} MiB", t.elapsed().as_millis(), rss_mib("VmRSS:"));
    let messages = [Message::new(Role::User, "Explain in three sentences what a Rust trait is.")?];
    let params = GenerationParams { max_tokens: MaxTokens::new(200)?, ..GenerationParams::default() };
    let started = Instant::now();
    let mut first = None;
    let mut chunks = 0u32;
    engine.generate(&messages, params, &mut |chunk| {
        first.get_or_insert_with(|| started.elapsed());
        chunks += 1;
        print!("{chunk}");
        ControlFlow::Continue(())
    })?;
    let total = started.elapsed();
    let first = first.unwrap_or_default();
    eprintln!(
        "\n---\nchunks={chunks} first_chunk={} ms total={} ms decode≈{:.1} chunks/s peak_rss={} MiB",
        first.as_millis(), total.as_millis(),
        (chunks.saturating_sub(1)) as f64 / (total - first).as_secs_f64(), rss_mib("VmHWM:")
    );
    Ok(())
}
