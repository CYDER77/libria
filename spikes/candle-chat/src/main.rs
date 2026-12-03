//! Spike: load a Qwen2 safetensors chat model with candle and stream a reply.
//!
//! Throwaway code for ADR 0001. Usage:
//!   candle-chat <model_dir> [f32|f16|bf16] [prompt]
//! Env: STOP_AFTER=<n> cancels after n chunks (checks cancellation),
//!      MAX_TOKENS=<n> (default 200), RAYON_NUM_THREADS for the CPU threads,
//!      LORA=<adapter dir> merges a PEFT LoRA adapter at load time.

use std::ops::ControlFlow;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::Instant;

use anyhow::{Context, Result, anyhow};
use candle_core::{DType, Device, Tensor};
use candle_nn::VarBuilder;
use candle_transformers::generation::{LogitsProcessor, Sampling};
use candle_transformers::models::qwen2;
use tokenizers::Tokenizer;

/// The shape of LibrIA's port, reduced to what the spike needs.
struct Message {
    role: &'static str,
    content: String,
}

/// An engine that owns the loaded model, driven from one plain thread.
struct CandleEngine {
    model: qwen2::ModelForCausalLM,
    tokenizer: Tokenizer,
    template: String,
    eos: Vec<u32>,
    device: Device,
}

impl CandleEngine {
    fn load(dir: &Path, dtype: DType) -> Result<Self> {
        let device = if cfg!(feature = "cuda") {
            Device::cuda_if_available(0)?
        } else {
            Device::Cpu
        };
        let config: qwen2::Config =
            serde_json::from_slice(&std::fs::read(dir.join("config.json"))?)?;
        let weights_path = dir.join("model.safetensors");
        let vb = if let Ok(adapter_dir) = std::env::var("LORA") {
            let base =
                candle_core::safetensors::BufferedSafetensors::new(std::fs::read(weights_path)?)?;
            let merged = LoraMerge::new(base, Path::new(&adapter_dir))?;
            VarBuilder::from_backend(Box::new(merged), dtype, device.clone())
        } else if std::env::var("MMAP").is_ok() {
            // SAFETY (spike): the file must not change while mapped.
            unsafe { VarBuilder::from_mmaped_safetensors(&[weights_path], dtype, &device)? }
        } else {
            // Safe variant: reads the whole file into memory instead of mapping it.
            VarBuilder::from_buffered_safetensors(std::fs::read(weights_path)?, dtype, &device)?
        };
        let model = qwen2::ModelForCausalLM::new(&config, vb)?;
        eprintln!("rss_after_load={} MiB", rss_mib("VmRSS:"));
        let tokenizer = Tokenizer::from_file(dir.join("tokenizer.json")).map_err(|e| anyhow!(e))?;
        let tok_config: serde_json::Value =
            serde_json::from_slice(&std::fs::read(dir.join("tokenizer_config.json"))?)?;
        let template = tok_config["chat_template"]
            .as_str()
            .context("no chat_template")?
            .to_owned();
        let gen_config: serde_json::Value =
            serde_json::from_slice(&std::fs::read(dir.join("generation_config.json"))?)?;
        let eos = match &gen_config["eos_token_id"] {
            serde_json::Value::Array(ids) => ids
                .iter()
                .filter_map(|v| v.as_u64())
                .map(|v| v as u32)
                .collect(),
            v => v.as_u64().map(|v| vec![v as u32]).unwrap_or_default(),
        };
        Ok(Self {
            model,
            tokenizer,
            template,
            eos,
            device,
        })
    }

    /// Same contract as `InferenceEngine::generate`: blocks, streams chunks,
    /// stops when `on_chunk` breaks.
    fn generate(
        &mut self,
        messages: &[Message],
        max_tokens: usize,
        on_chunk: &mut dyn FnMut(&str) -> ControlFlow<()>,
    ) -> Result<GenStats> {
        let prompt = self.render(messages)?;
        let encoding = self
            .tokenizer
            .encode(prompt, false)
            .map_err(|e| anyhow!(e))?;
        let prompt_ids = encoding.get_ids().to_vec();
        let mut logits_processor = LogitsProcessor::from_sampling(
            42,
            Sampling::TopP {
                p: 0.95,
                temperature: 0.8,
            },
        );
        self.model.clear_kv_cache();
        let started = Instant::now();
        let mut first_chunk = None;
        let mut generated: Vec<u32> = Vec::new();
        let mut emitted = 0usize; // bytes of decoded text already handed out
        let mut input = prompt_ids.clone();
        let mut offset = 0;
        let mut cancelled = false;
        for _ in 0..max_tokens {
            let ids = Tensor::new(input.as_slice(), &self.device)?.unsqueeze(0)?;
            let logits = self.model.forward(&ids, offset)?;
            let logits = logits.squeeze(0)?.squeeze(0)?.to_dtype(DType::F32)?;
            offset += input.len();
            let next = logits_processor.sample(&logits)?;
            if self.eos.contains(&next) {
                break;
            }
            generated.push(next);
            input = vec![next];
            // Decode everything generated so far and hand out the new tail,
            // unless it ends inside a multi-byte character.
            let text = self
                .tokenizer
                .decode(&generated, true)
                .map_err(|e| anyhow!(e))?;
            if text.len() > emitted && !text.ends_with('\u{FFFD}') {
                first_chunk.get_or_insert_with(|| started.elapsed());
                if on_chunk(&text[emitted..]).is_break() {
                    cancelled = true;
                    break;
                }
                emitted = text.len();
            }
        }
        Ok(GenStats {
            prompt_tokens: prompt_ids.len(),
            generated_tokens: generated.len(),
            first_chunk_ms: first_chunk.map(|d| d.as_millis()).unwrap_or(0),
            total_ms: started.elapsed().as_millis(),
            cancelled,
        })
    }

    fn render(&self, messages: &[Message]) -> Result<String> {
        let mut env = minijinja::Environment::new();
        env.add_template("chat", &self.template)?;
        let messages: Vec<_> = messages
            .iter()
            .map(|m| minijinja::context! { role => m.role, content => m.content.clone() })
            .collect();
        Ok(env
            .get_template("chat")?
            .render(minijinja::context! { messages, add_generation_prompt => true })?)
    }
}

/// Loads base weights and adds a PEFT LoRA adapter's delta to each weight it
/// targets, once, at load time: W' = W + (alpha / r) * B @ A. Works for any
/// architecture, since it only renames tensors.
struct LoraMerge {
    base: candle_core::safetensors::BufferedSafetensors,
    deltas: std::collections::HashMap<String, Tensor>,
}

impl LoraMerge {
    fn new(
        base: candle_core::safetensors::BufferedSafetensors,
        adapter_dir: &Path,
    ) -> Result<Self> {
        let config: serde_json::Value =
            serde_json::from_slice(&std::fs::read(adapter_dir.join("adapter_config.json"))?)?;
        let r = config["r"].as_f64().context("r")?;
        let alpha = config["lora_alpha"].as_f64().context("lora_alpha")?;
        let scale = alpha / r;
        let adapter = candle_core::safetensors::load(
            adapter_dir.join("adapter_model.safetensors"),
            &Device::Cpu,
        )?;
        let mut deltas = std::collections::HashMap::new();
        for (name, a) in &adapter {
            let Some(stem) = name.strip_suffix(".lora_A.weight") else {
                continue;
            };
            let b = adapter
                .get(&format!("{stem}.lora_B.weight"))
                .context("lora_B")?;
            let delta = (b.to_dtype(DType::F32)?.matmul(&a.to_dtype(DType::F32)?)? * scale)?;
            let target = format!("{}.weight", stem.trim_start_matches("base_model.model."));
            deltas.insert(target, delta);
        }
        eprintln!("lora: {} weights get a delta (scale {scale})", deltas.len());
        Ok(Self { base, deltas })
    }

    fn merged(&self, name: &str, weight: Tensor, dtype: DType) -> candle_core::Result<Tensor> {
        match self.deltas.get(name) {
            None => Ok(weight),
            Some(delta) => {
                (weight.to_dtype(DType::F32)? + delta.to_device(weight.device())?)?.to_dtype(dtype)
            }
        }
    }
}

impl candle_nn::var_builder::SimpleBackend for LoraMerge {
    fn get(
        &self,
        s: candle_core::Shape,
        name: &str,
        h: candle_nn::Init,
        dtype: DType,
        dev: &Device,
    ) -> candle_core::Result<Tensor> {
        let weight =
            candle_nn::var_builder::SimpleBackend::get(&self.base, s, name, h, dtype, dev)?;
        self.merged(name, weight, dtype)
    }

    fn get_unchecked(&self, name: &str, dtype: DType, dev: &Device) -> candle_core::Result<Tensor> {
        let weight =
            candle_nn::var_builder::SimpleBackend::get_unchecked(&self.base, name, dtype, dev)?;
        self.merged(name, weight, dtype)
    }

    fn contains_tensor(&self, name: &str) -> bool {
        candle_nn::var_builder::SimpleBackend::contains_tensor(&self.base, name)
    }
}

#[derive(Debug)]
struct GenStats {
    prompt_tokens: usize,
    generated_tokens: usize,
    first_chunk_ms: u128,
    total_ms: u128,
    cancelled: bool,
}

fn peak_rss_mib() -> u64 {
    rss_mib("VmHWM:")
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
            .context("usage: candle-chat <model_dir> [f32|bf16] [prompt]")?,
    );
    let dtype = match args.get(2).map(String::as_str) {
        Some("bf16") => DType::BF16,
        Some("f16") => DType::F16,
        _ => DType::F32,
    };
    let prompt = args
        .get(3)
        .cloned()
        .unwrap_or_else(|| "Explain in three sentences what a Rust trait is.".into());
    let stop_after: Option<usize> = std::env::var("STOP_AFTER")
        .ok()
        .and_then(|v| v.parse().ok());
    let max_tokens: usize = std::env::var("MAX_TOKENS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(200);

    // The engine lives on a worker thread of its own, like LibrIA's engine thread.
    let (tx, rx) = mpsc::channel::<String>();
    let worker = std::thread::spawn(move || -> Result<(u128, GenStats)> {
        let t = Instant::now();
        let mut engine = CandleEngine::load(&dir, dtype)?;
        let load_ms = t.elapsed().as_millis();
        let messages = [Message {
            role: "user",
            content: prompt,
        }];
        let mut chunks = 0usize;
        let stats = engine.generate(&messages, max_tokens, &mut |chunk| {
            chunks += 1;
            let _ = tx.send(chunk.to_owned());
            match stop_after {
                Some(n) if chunks >= n => ControlFlow::Break(()),
                _ => ControlFlow::Continue(()),
            }
        })?;
        Ok((load_ms, stats))
    });
    let mut chunk_count = 0;
    for chunk in rx {
        chunk_count += 1;
        print!("{chunk}");
        use std::io::Write;
        std::io::stdout().flush()?;
    }
    let (load_ms, stats) = worker.join().map_err(|_| anyhow!("worker panicked"))??;
    let decode_ms = stats.total_ms.saturating_sub(stats.first_chunk_ms).max(1);
    eprintln!(
        "\n---\ndtype={dtype:?} load={load_ms} ms chunks={chunk_count} {stats:?} \
         decode={:.1} tok/s peak_rss={} MiB",
        (stats.generated_tokens.saturating_sub(1)) as f64 * 1000.0 / decode_ms as f64,
        peak_rss_mib()
    );
    Ok(())
}
