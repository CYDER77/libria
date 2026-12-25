use candle_core::{DType, Device, Tensor};
use candle_nn::VarBuilder;
use candle_transformers::models::qwen2::Config as Qwen2Config;
use libria_application::ports::InferenceError;
use libria_domain::{AttentionShape, Reason};
use serde::Deserialize;
use serde::de::DeserializeOwned;

use crate::errors::failure;
use crate::folder::CONFIG;
use crate::memory::{Attention, count};
use crate::qwen2::Qwen2;

/// The `model_type` of every architecture this engine runs, as a model's
/// `config.json` names it: what the catalogue shows a model with, to say
/// whether this version of LibrIA can run it.
pub const SUPPORTED_ARCHITECTURES: &[&str] = &[QWEN2];

/// The class of network of each architecture this engine runs, as a model's
/// `config.json` names it (`architectures`): the one that writes text. The
/// others of the same architecture score a text, or turn it into numbers.
pub(crate) const NETWORK_CLASSES: &[&str] = &["Qwen2ForCausalLM"];

/// The type the weights of every architecture are first converted to when
/// they load (see [`Architecture::dtype`]).
pub(crate) const LOADED_DTYPE: DType = DType::F16;

/// How many tokens of a conversation a model reads at a time. The memory
/// that takes grows with the size of the block times the length of the
/// conversation. Measured in F16 with Qwen2.5-0.5B on 2,048 tokens: 175
/// tokens a second by 512, 170 by 256, 148 by 128 and 141 all at once.
pub(crate) const READ_BLOCK: usize = 256;

/// Alibaba's Qwen2 and Qwen2.5 families.
const QWEN2: &str = "qwen2";

/// The architectures this engine runs: a closed list, read from the
/// `model_type` of the model's `config.json` and mapped to candle's own
/// implementation of each (ADR 0001). Each comes with its settings, read
/// from the same file.
#[derive(Debug, Clone)]
pub(crate) enum Architecture {
    /// Alibaba's Qwen2 and Qwen2.5 families.
    Qwen2(Qwen2Config),
}

impl Architecture {
    /// The architecture `config` (the text of `config.json`) describes.
    /// Any other is refused with [`Reason::UnknownArchitecture`],
    /// named as the file names it.
    pub(crate) fn from_config(config: &str) -> Result<Self, InferenceError> {
        let ModelType { model_type } = parse(config)?;
        let model_type = model_type.ok_or_else(|| {
            InferenceError::EngineFailure(format!("{CONFIG} does not name its model_type"))
        })?;
        match model_type.as_str() {
            QWEN2 => Ok(Self::Qwen2(parse(config)?)),
            _ => Err(Reason::UnknownArchitecture(model_type).into()),
        }
    }

    /// The type the weights are first converted to when they load. F16
    /// halves the memory of F32; BF16, the type most weights are stored in,
    /// runs five times slower on the CPU (ADR 0001). It suits a family, not
    /// each of its models: the engine loads one whose numbers outgrow it
    /// again in F32.
    pub(crate) fn dtype(&self) -> DType {
        match self {
            Self::Qwen2(_) => LOADED_DTYPE,
        }
    }

    /// The longest conversation the model was trained to read, in tokens. For
    /// one trained to look only so far back, which this engine does not do,
    /// what it sees at once.
    pub(crate) fn trained_context(&self) -> usize {
        match self {
            Self::Qwen2(config) if config.use_sliding_window => {
                config.max_position_embeddings.min(config.sliding_window)
            }
            Self::Qwen2(config) => config.max_position_embeddings,
        }
    }

    /// The shape of the model's attention, which decides the memory a
    /// reply takes.
    pub(crate) fn attention(&self) -> Attention {
        match self {
            Self::Qwen2(config) => Attention {
                heads: count(config.num_attention_heads),
                kept: AttentionShape {
                    layers: count(config.num_hidden_layers),
                    kept_heads: count(config.num_key_value_heads),
                    // Qwen2 splits the hidden size evenly between heads.
                    head_size: count(
                        config
                            .hidden_size
                            .checked_div(config.num_attention_heads)
                            .unwrap_or(0),
                    ),
                },
            },
        }
    }

    /// Builds the model from its `weights`, which candle converts to
    /// [`Self::dtype`] as it reads them.
    pub(crate) fn build(&self, weights: VarBuilder) -> candle_core::Result<Model> {
        match self {
            Self::Qwen2(config) => Ok(Model::Qwen2(Qwen2::new(config, weights)?)),
        }
    }
}

/// The part of `config.json` that names the architecture.
#[derive(Deserialize)]
struct ModelType {
    #[serde(default)]
    model_type: Option<String>,
}

/// Reads `config.json`, whose text is `config`, as a `T`.
fn parse<T: DeserializeOwned>(config: &str) -> Result<T, InferenceError> {
    serde_json::from_str(config)
        .map_err(|error| failure(&format!("{CONFIG} cannot be read"), error))
}

/// A model in memory, ready to write.
#[derive(Debug)]
pub(crate) enum Model {
    /// A model of the Qwen2 architecture.
    Qwen2(Qwen2),
}

impl Model {
    /// The model's score for each token of its vocabulary to come after
    /// `input`, whose first token sits at `position`, after the tokens it
    /// read before. It keeps what it read of `input` for the next call.
    ///
    /// A long `input` is read in blocks of [`READ_BLOCK`] tokens.
    pub(crate) fn next_token_scores(
        &mut self,
        input: &[u32],
        position: usize,
        device: &Device,
    ) -> candle_core::Result<Tensor> {
        let mut scores = None;
        let places = (position..).step_by(READ_BLOCK);
        for (block, position) in input.chunks(READ_BLOCK).zip(places) {
            let block = Tensor::new(block, device)?.unsqueeze(0)?;
            scores = Some(match self {
                Self::Qwen2(model) => model.next_token_scores(&block, position)?,
            });
        }
        scores.ok_or_else(|| candle_core::Error::Msg("nothing to read".to_owned()))
    }

    /// Forgets the tokens read so far, which frees the memory it kept them
    /// in (its key-value cache).
    pub(crate) fn forget(&mut self) {
        match self {
            Self::Qwen2(model) => model.forget(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The `config.json` of a tiny Qwen2 model: 2 layers, 4 attention
    /// heads of 4 values each, sharing 2 key and value heads.
    const TINY_QWEN2: &str = r#"{
        "architectures": ["Qwen2ForCausalLM"],
        "model_type": "qwen2",
        "vocab_size": 300,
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
        "eos_token_id": 299
    }"#;

    #[test]
    fn a_qwen2_model_is_run_in_f16_within_the_context_it_was_trained_on() {
        let architecture = Architecture::from_config(TINY_QWEN2).unwrap();

        assert!(matches!(architecture, Architecture::Qwen2(_)));
        assert_eq!(architecture.dtype(), DType::F16);
        assert_eq!(architecture.trained_context(), 64);
    }

    #[test]
    fn a_model_that_looks_only_so_far_back_reads_no_longer_a_conversation() {
        let trained_with = |sliding: &str| {
            let config = TINY_QWEN2
                .replace(r#""sliding_window": 64"#, r#""sliding_window": 48"#)
                .replace(r#""use_sliding_window": false"#, sliding);
            Architecture::from_config(&config)
                .unwrap()
                .trained_context()
        };

        assert_eq!(trained_with(r#""use_sliding_window": true"#), 48);
        // Most say how far, and that they do not use it.
        assert_eq!(trained_with(r#""use_sliding_window": false"#), 64);
    }

    #[test]
    fn the_attention_shape_comes_from_the_config() {
        let architecture = Architecture::from_config(TINY_QWEN2).unwrap();

        assert_eq!(
            architecture.attention(),
            Attention {
                heads: 4,
                kept: AttentionShape {
                    layers: 2,
                    kept_heads: 2,
                    head_size: 4,
                },
            }
        );
    }

    #[test]
    fn every_architecture_listed_as_supported_is_run_and_no_other() {
        for name in SUPPORTED_ARCHITECTURES {
            let config = format!(r#"{{"model_type": "{name}"}}"#);

            // Refused for its missing settings, never for its name.
            assert!(
                !matches!(
                    Architecture::from_config(&config),
                    Err(InferenceError::Unusable {
                        reason: Reason::UnknownArchitecture(_),
                        ..
                    })
                ),
                "{name}"
            );
        }
        assert_eq!(SUPPORTED_ARCHITECTURES, ["qwen2"]);
    }

    #[test]
    fn another_architecture_is_refused_by_its_name() {
        let config = r#"{"model_type": "mamba", "hidden_size": 768}"#;

        assert_eq!(
            Architecture::from_config(config).unwrap_err(),
            Reason::UnknownArchitecture("mamba".to_owned()).into()
        );
    }

    #[test]
    fn a_config_that_names_no_architecture_is_an_engine_failure() {
        assert!(matches!(
            Architecture::from_config(r#"{"hidden_size": 768}"#),
            Err(InferenceError::EngineFailure(_))
        ));
    }

    #[test]
    fn a_config_that_is_not_json_is_an_engine_failure() {
        assert!(matches!(
            Architecture::from_config("<html>"),
            Err(InferenceError::EngineFailure(text)) if text.contains("config.json")
        ));
    }

    #[test]
    fn a_qwen2_config_that_lacks_a_setting_is_an_engine_failure() {
        let config = r#"{"model_type": "qwen2", "vocab_size": 300}"#;

        assert!(matches!(
            Architecture::from_config(config),
            Err(InferenceError::EngineFailure(text)) if text.contains("hidden_size")
        ));
    }
}
