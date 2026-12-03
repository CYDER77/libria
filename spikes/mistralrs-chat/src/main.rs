//! Spike: load a safetensors chat model with mistral.rs and stream a reply.
//!
//! Throwaway code for ADR 0001. Usage:
//!   mistralrs-chat <model_dir> [auto|f32|bf16] [prompt]
//! Env: ISQ=Q4K|Q8_0|... quantizes at load time,
//!      STOP_AFTER=<n> drops the stream after n chunks, then asks again
//!      (checks cancellation and that the engine stays usable),
//!      MAX_TOKENS=<n> (default 200), LORA=<adapter dir> loads a LoRA adapter.

use std::ops::ControlFlow;
use std::path::PathBuf;

use std::sync::mpsc;
use std::time::Instant;

use anyhow::{Context, Result, anyhow};
use mistralrs::blocking::BlockingModel;
use mistralrs::{
    IsqType, LoraModelBuilder, ModelDType, RequestBuilder, Response, TextMessageRole,
    TextModelBuilder, TokenSource,
};

/// The engine, as LibrIA's port would hold it: built and driven from one
/// plain thread. `BlockingModel` owns a tokio runtime of its own.
struct MistralEngine {
    model: BlockingModel,
}

#[derive(Debug)]
struct GenStats {
    chunks: usize,
    completion_tokens: Option<usize>,
    first_chunk_ms: u128,
    total_ms: u128,
    decode_tok_s: Option<f32>,
    cancelled: bool,
}

impl MistralEngine {
    fn load(
        dir: &str,
        dtype: ModelDType,
        isq: Option<IsqType>,
        lora: Option<String>,
    ) -> Result<Self> {
        let mut builder = TextModelBuilder::new(dir)
            .with_dtype(dtype)
            .with_force_cpu()
            // Never read the user's Hugging Face token.
            .with_token_source(TokenSource::None)
            .with_logging();
        if let Some(isq) = isq {
            builder = builder.with_isq(isq);
        }
        let model = match lora {
            None => BlockingModel::from_builder(builder)?,
            Some(adapter) => {
                let rt = std::sync::Arc::new(tokio_runtime()?);
                let model = rt.block_on(
                    LoraModelBuilder::from_text_model_builder(builder, vec![adapter]).build(),
                )?;
                BlockingModel::new(model, rt)
            }
        };
        Ok(Self { model })
    }

    /// Same contract as `InferenceEngine::generate`: blocks, streams chunks,
    /// stops when `on_chunk` breaks (by dropping the stream).
    fn generate(
        &mut self,
        user_message: &str,
        max_tokens: usize,
        on_chunk: &mut dyn FnMut(&str) -> ControlFlow<()>,
    ) -> Result<GenStats> {
        let request = RequestBuilder::new()
            .add_message(TextMessageRole::User, user_message)
            .set_sampler_temperature(0.8)
            .set_sampler_topp(0.95)
            .set_sampler_max_len(max_tokens);
        let started = Instant::now();
        let mut stats = GenStats {
            chunks: 0,
            completion_tokens: None,
            first_chunk_ms: 0,
            total_ms: 0,
            decode_tok_s: None,
            cancelled: false,
        };
        let stream = self.model.stream_chat_request(request)?;
        for response in stream {
            match response {
                Response::Chunk(chunk) => {
                    if let Some(usage) = &chunk.usage {
                        stats.completion_tokens = Some(usage.completion_tokens);
                        stats.decode_tok_s = Some(usage.avg_compl_tok_per_sec);
                    }
                    let Some(choice) = chunk.choices.first() else {
                        continue;
                    };
                    if let Some(text) = choice.delta.content.as_deref().filter(|t| !t.is_empty()) {
                        if stats.chunks == 0 {
                            stats.first_chunk_ms = started.elapsed().as_millis();
                        }
                        stats.chunks += 1;
                        if on_chunk(text).is_break() {
                            stats.cancelled = true;
                            break; // the stream is dropped here
                        }
                    }
                    if choice.finish_reason.is_some() {
                        // The usage comes with the last chunk; keep reading.
                    }
                }
                Response::Done(_) => break,
                Response::ModelError(e, _) => return Err(anyhow!("model error: {e}")),
                Response::InternalError(e) => return Err(anyhow!("internal error: {e}")),
                Response::ValidationError(e) => return Err(anyhow!("validation error: {e}")),
                _ => {}
            }
        }
        stats.total_ms = started.elapsed().as_millis();
        Ok(stats)
    }
}

// mistralrs does not re-export tokio: the LoRA builder has no blocking
// wrapper, so the spike builds the runtime itself.
fn tokio_runtime() -> Result<tokio::runtime::Runtime> {
    Ok(tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?)
}

fn rss_mib(key: &str) -> u64 {
    std::fs::read_to_string("/proc/self/status")
        .ok()
        .and_then(|s| {
            s.lines()
                .find(|l| l.starts_with(key))
                .and_then(|l| l.split_whitespace().nth(1))
                .and_then(|kb| kb.parse::<u64>().ok())
        })
        .map(|kb| kb / 1024)
        .unwrap_or(0)
}

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().collect();
    let dir = PathBuf::from(
        args.get(1)
            .context("usage: mistralrs-chat <model_dir> [auto|f32|bf16] [prompt]")?,
    );
    let dir = dir.canonicalize()?.to_string_lossy().into_owned();
    let dtype = match args.get(2).map(String::as_str) {
        Some("f32") => ModelDType::F32,
        Some("bf16") => ModelDType::BF16,
        _ => ModelDType::Auto,
    };
    let prompt = args
        .get(3)
        .cloned()
        .unwrap_or_else(|| "Explain in three sentences what a Rust trait is.".into());
    let isq = std::env::var("ISQ")
        .ok()
        .map(|v| mistralrs::parse_isq_value(&v, None))
        .transpose()
        .map_err(|e| anyhow!("{e}"))?;
    let lora = std::env::var("LORA").ok();
    let stop_after: Option<usize> = std::env::var("STOP_AFTER")
        .ok()
        .and_then(|v| v.parse().ok());
    let max_tokens: usize = std::env::var("MAX_TOKENS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(200);

    let (tx, rx) = mpsc::channel::<String>();
    let worker = std::thread::spawn(move || -> Result<()> {
        let t = Instant::now();
        let mut engine = MistralEngine::load(&dir, dtype, isq, lora)?;
        eprintln!(
            "load={} ms rss_after_load={} MiB",
            t.elapsed().as_millis(),
            rss_mib("VmRSS:")
        );
        let mut chunks = 0usize;
        let stats = engine.generate(&prompt, max_tokens, &mut |chunk| {
            chunks += 1;
            let _ = tx.send(chunk.to_owned());
            match stop_after {
                Some(n) if chunks >= n => ControlFlow::Break(()),
                _ => ControlFlow::Continue(()),
            }
        })?;
        eprintln!("\n--- first: {stats:?}");
        if stop_after.is_some() {
            // After a cancel, the next reply must still come, and come soon.
            let _ = tx.send("\n[second request]\n".into());
            let stats = engine.generate("Say hello in French.", 30, &mut |chunk| {
                let _ = tx.send(chunk.to_owned());
                ControlFlow::Continue(())
            })?;
            eprintln!("\n--- second: {stats:?}");
        }
        Ok(())
    });
    for chunk in rx {
        print!("{chunk}");
        use std::io::Write;
        std::io::stdout().flush()?;
    }
    worker.join().map_err(|_| anyhow!("worker panicked"))??;
    eprintln!("peak_rss={} MiB", rss_mib("VmHWM:"));
    Ok(())
}
