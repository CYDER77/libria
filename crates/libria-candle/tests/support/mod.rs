//! Tiny safetensors models written by the tests, so that the engine can
//! load and run one without any model on disk: a Qwen2 network of a few
//! thousand weights, set so that it always writes the same token, with a
//! tokenizer of one token per byte.

// Each test file uses its own part of this module.
#![allow(dead_code)]

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

use candle_core::{DType, Device, Tensor};
use candle_nn::{VarBuilder, VarMap};
use candle_transformers::models::qwen2;
use libria_domain::{ModelDescriptor, ModelFormat};

/// The tiny model's `config.json`: 2 layers, 4 attention heads, trained on
/// 64 tokens at most, so a short conversation already fills its window.
pub const CONFIG: &str = r#"{
    "architectures": ["Qwen2ForCausalLM"],
    "model_type": "qwen2",
    "vocab_size": 260,
    "hidden_size": 16,
    "intermediate_size": 32,
    "num_hidden_layers": 2,
    "num_attention_heads": 4,
    "num_key_value_heads": 2,
    "max_position_embeddings": 64,
    "sliding_window": 64,
    "max_window_layers": 2,
    "tie_word_embeddings": false,
    "rope_theta": 10000.0,
    "rms_norm_eps": 1e-6,
    "use_sliding_window": false,
    "hidden_act": "silu",
    "torch_dtype": "bfloat16",
    "eos_token_id": 257
}"#;

/// How many tokens the tiny model was trained to read at once.
pub const TRAINED_CONTEXT: usize = 64;

/// The tiny model's special tokens, after the 256 byte tokens.
const IM_START: u32 = 256;
const IM_END: u32 = 257;
const END_OF_TEXT: u32 = 258;

/// A ChatML template, the layout of Qwen's models.
const TEMPLATE: &str = "{% for message in messages %}<|im_start|>{{ message.role }}\n{{ message.content }}<|im_end|>\n{% endfor %}{% if add_generation_prompt %}<|im_start|>assistant\n{% endif %}";

/// What a tiny model writes, whatever it is asked.
#[derive(Debug, Clone, Copy)]
pub enum Writes {
    /// This ASCII character, again and again, until it is stopped.
    Letter(char),
    /// Its end-of-turn token at once: an empty reply.
    Nothing,
}

/// Writes a tiny Qwen2 model in `folder`, created if needed, and returns
/// its description.
pub fn write_tiny_model(folder: &Path, writes: Writes) -> ModelDescriptor {
    write_tiny_model_with_template(folder, writes, TEMPLATE)
}

/// When a tiny model's numbers are too large for F16, though not for F32.
#[derive(Debug, Clone, Copy)]
pub enum OutgrowsF16 {
    /// Whatever it reads, as DeepSeek-R1-Distill-Qwen-1.5B.
    Always,
    /// Once this ASCII character is in the conversation.
    Reading(char),
}

/// A tiny model that always writes `writes`, but whose attention gives
/// numbers F16 cannot hold.
pub fn write_tiny_model_outgrowing_f16(
    folder: &Path,
    writes: Writes,
    when: OutgrowsF16,
) -> ModelDescriptor {
    let model = write_tiny_model(folder, writes);
    let mut weights = weights(writes);
    outgrow_f16(&mut weights, when);
    candle_core::safetensors::save(&weights, folder.join("model.safetensors")).unwrap();
    model
}

/// Makes the attention's queries and keys worth thousands, so that their
/// products pass 65,504, the largest number F16 holds. What they weigh
/// stays zero: in F32, the model writes what it wrote.
fn outgrow_f16(weights: &mut HashMap<String, Tensor>, when: OutgrowsF16) {
    let replaced = |weight: &Tensor, values: Vec<f32>| {
        let weight = Tensor::from_vec(values, weight.shape(), &Device::Cpu).unwrap();
        weight.to_dtype(DType::BF16).unwrap()
    };
    let attention = |name: &str, end: &str| {
        name.ends_with(&format!("q_proj.{end}")) || name.ends_with(&format!("k_proj.{end}"))
    };
    for (name, weight) in weights.iter_mut() {
        let size = weight.elem_count();
        match when {
            OutgrowsF16::Always if attention(name, "bias") => {
                *weight = replaced(weight, vec![1_024.0; size]);
            }
            // The difference between a token's first two values: none for
            // the ones of every token but the chosen one.
            OutgrowsF16::Reading(_) if attention(name, "weight") => {
                let width = weight.dim(1).unwrap();
                let row = (0..size).map(|place| match place % width {
                    0 => 1_024.0,
                    1 => -1_024.0,
                    _ => 0.0,
                });
                *weight = replaced(weight, row.collect());
            }
            OutgrowsF16::Reading(letter) if name.contains("embed_tokens") => {
                let width = weight.dim(1).unwrap();
                let second = usize::from(u8::try_from(letter).unwrap()) * width + 1;
                let mut values = vec![1.0; size];
                values[second] = 0.0;
                *weight = replaced(weight, values);
            }
            _ => {}
        }
    }
}

/// The same as [`write_tiny_model`], with this chat template.
pub fn write_tiny_model_with_template(
    folder: &Path,
    writes: Writes,
    template: &str,
) -> ModelDescriptor {
    fs::create_dir_all(folder).unwrap();
    fs::write(folder.join("config.json"), CONFIG).unwrap();
    fs::write(
        folder.join("generation_config.json"),
        r#"{"eos_token_id": [257, 258]}"#,
    )
    .unwrap();
    fs::write(folder.join("tokenizer.json"), tokenizer_json()).unwrap();
    let tokenizer_config = serde_json::json!({
        "chat_template": template,
        "bos_token": null,
        "eos_token": "<|im_end|>",
    });
    fs::write(
        folder.join("tokenizer_config.json"),
        tokenizer_config.to_string(),
    )
    .unwrap();
    candle_core::safetensors::save(&weights(writes), folder.join("model.safetensors")).unwrap();
    safetensors_model(folder)
}

/// The description of the safetensors model in `folder`.
pub fn safetensors_model(folder: impl Into<PathBuf>) -> ModelDescriptor {
    ModelDescriptor::new("Tiny model", folder, ModelFormat::Safetensors).unwrap()
}

/// The token the model always writes.
fn token(writes: Writes) -> u32 {
    match writes {
        Writes::Letter(letter) => u32::from(u8::try_from(letter).unwrap()),
        Writes::Nothing => IM_END,
    }
}

/// The weights of a Qwen2 network that always writes `writes`, stored in
/// BF16 as real models are.
///
/// Every token reads as the same vector of ones, the attention and the
/// feed-forward layers add nothing to it, and the output layer scores
/// only the chosen token: whatever the conversation, it wins.
fn weights(writes: Writes) -> HashMap<String, Tensor> {
    let config: qwen2::Config = serde_json::from_str(CONFIG).unwrap();
    // Building the network on an empty VarMap names and shapes every
    // weight it needs, as candle will look for them.
    let names = VarMap::new();
    let builder = VarBuilder::from_varmap(&names, DType::F32, &Device::Cpu);
    qwen2::ModelForCausalLM::new(&config, builder).unwrap();
    let mut weights: HashMap<String, Tensor> = names
        .data()
        .lock()
        .unwrap()
        .iter()
        .map(|(name, var)| {
            let shape = var.as_tensor().shape();
            let value = if name.contains("embed_tokens") || name.ends_with("norm.weight") {
                Tensor::ones(shape, DType::F32, &Device::Cpu)
            } else {
                Tensor::zeros(shape, DType::F32, &Device::Cpu)
            };
            (name.clone(), value.unwrap())
        })
        .collect();
    let mut scores = vec![0f32; config.vocab_size * config.hidden_size];
    let row = usize::try_from(token(writes)).unwrap() * config.hidden_size;
    scores[row..row + config.hidden_size].fill(1.0);
    let output = Tensor::from_vec(
        scores,
        (config.vocab_size, config.hidden_size),
        &Device::Cpu,
    );
    weights.insert("lm_head.weight".to_owned(), output.unwrap());
    weights
        .into_iter()
        .map(|(name, weight)| (name, weight.to_dtype(DType::BF16).unwrap()))
        .collect()
}

/// A byte-level BPE tokenizer, as GPT-2's and Qwen's: one token per byte,
/// written as the printable character GPT-2 maps it to, and no merge, plus
/// ChatML's special tokens.
fn tokenizer_json() -> String {
    let vocab: serde_json::Map<String, serde_json::Value> = (0..=255u8)
        .map(|byte| (byte_char(byte).to_string(), serde_json::json!(byte)))
        .collect();
    let special = |id: u32, content: &str| {
        serde_json::json!({
            "id": id, "content": content, "single_word": false, "lstrip": false,
            "rstrip": false, "normalized": false, "special": true,
        })
    };
    let byte_level = serde_json::json!({
        "type": "ByteLevel", "add_prefix_space": false, "trim_offsets": false, "use_regex": true,
    });
    serde_json::json!({
        "version": "1.0",
        "truncation": null,
        "padding": null,
        "added_tokens": [
            special(IM_START, "<|im_start|>"),
            special(IM_END, "<|im_end|>"),
            special(END_OF_TEXT, "<|endoftext|>"),
        ],
        "normalizer": null,
        "pre_tokenizer": byte_level,
        "post_processor": null,
        "decoder": byte_level,
        "model": {
            "type": "BPE", "dropout": null, "unk_token": null,
            "continuing_subword_prefix": null, "end_of_word_suffix": null,
            "fuse_unk": false, "byte_fallback": false, "ignore_merges": false,
            "vocab": vocab, "merges": [],
        },
    })
    .to_string()
}

/// The character GPT-2's byte-level tokenizers write for `byte`: itself
/// when printable, else one of the characters after U+00FF, in order.
fn byte_char(byte: u8) -> char {
    let printable = |b: u8| matches!(b, b'!'..=b'~' | 0xA1..=0xAC | 0xAE..=0xFF);
    if printable(byte) {
        char::from(byte)
    } else {
        let rank = (0..byte).filter(|&b| !printable(b)).count();
        char::from_u32(256 + u32::try_from(rank).unwrap()).unwrap()
    }
}
