use candle_core::DType;
use candle_nn::VarBuilder;
use libria_application::ports::InferenceError;
use libria_domain::Reason;
use serde_json::Value;

use crate::config::read_as;
use crate::decoder::plan::Plan;
use crate::decoder::{Decoder, OUTPUTS, network_prefix};
use crate::errors::failure;
use crate::families::{FAMILIES, Family};
use crate::folder::CONFIG;
use crate::memory::Attention;
use crate::network::Model;

/// The `model_type` of every architecture this engine runs, as a model's
/// `config.json` names it: what the catalogue shows a model with, to say
/// whether this version of LibrIA can run it.
pub const SUPPORTED_ARCHITECTURES: &[&str] = &model_types(&FAMILIES);

/// The class of network of each architecture this engine runs, as a model's
/// `config.json` names it (`architectures`): the one that writes text. The
/// others of the same architecture score a text, or turn it into numbers.
pub(crate) const NETWORK_CLASSES: &[&str] = &classes(&FAMILIES);

/// The type the weights of nearly every architecture are first converted to
/// when they load (see [`Architecture::dtype`]).
pub(crate) const LOADED_DTYPE: DType = DType::F16;

const fn model_types<const N: usize>(families: &[Family; N]) -> [&'static str; N] {
    let mut names = [""; N];
    let mut place = 0;
    while place < N {
        names[place] = families[place].model_type;
        place += 1;
    }
    names
}

const fn classes<const N: usize>(families: &[Family; N]) -> [&'static str; N] {
    let mut names = [""; N];
    let mut place = 0;
    while place < N {
        names[place] = families[place].class;
        place += 1;
    }
    names
}

/// The architecture of a model: its family, one of a closed list read from
/// the `model_type` of the model's `config.json` (ADR 0001), and the plan of
/// its network, read from the same file.
#[derive(Debug, Clone)]
pub(crate) struct Architecture {
    family: Family,
    plan: Plan,
}

impl Architecture {
    /// The architecture `config` (the text of `config.json`) describes. Of a
    /// model that also reads images, that of the part that writes text.
    ///
    /// Any other is refused with [`Reason::UnknownArchitecture`], named as
    /// the file names it, and so is a network of a family it runs that does
    /// something else than write text, such as score it, by its class.
    pub(crate) fn from_config(config: &str) -> Result<Self, InferenceError> {
        let config: Value = serde_json::from_str(config)
            .map_err(|error| failure(&format!("{CONFIG} cannot be read"), error))?;
        let model_type: Option<String> = read_as(config["model_type"].clone())?;
        let model_type = model_type.ok_or_else(|| {
            InferenceError::EngineFailure(format!("{CONFIG} does not name its model_type"))
        })?;
        let Some(family) = FAMILIES.iter().find(|one| one.model_type == model_type) else {
            return Err(Reason::UnknownArchitecture(model_type).into());
        };
        // The same rule as the domain's `judge`, for a folder no catalogue
        // told of.
        if let Some(class) = config["architectures"][0].as_str()
            && !NETWORK_CLASSES.contains(&class)
        {
            return Err(Reason::UnknownArchitecture(class.to_owned()).into());
        }
        if let Some(method) = compression(&config) {
            return Err(Reason::UnsupportedQuantization(method).into());
        }
        Ok(Self {
            family: *family,
            plan: (family.plan)(config.get("text_config").unwrap_or(&config))?,
        })
    }

    /// The type the weights are first converted to when they load. It suits
    /// a family, not each of its models: the engine loads one whose numbers
    /// outgrow it again in F32.
    pub(crate) fn dtype(&self) -> DType {
        self.family.dtype
    }

    /// The longest conversation the model was trained to read, in tokens. For
    /// one trained to look only so far back, which this engine does not do,
    /// what it sees at once.
    pub(crate) fn trained_context(&self) -> usize {
        self.plan.trained_context
    }

    /// The shape of the model's attention, which decides the memory a
    /// reply takes.
    pub(crate) fn attention(&self) -> Attention {
        self.plan.attention_memory()
    }

    /// Whether the network reads the weight called `name`, one of `names`,
    /// those of the files: a model that also reads images has others, which
    /// are left on the disk.
    pub(crate) fn reads(names: &[String]) -> impl Fn(&str) -> bool {
        let prefix = network_prefix(|name| names.iter().any(|one| one == name));
        move |name| {
            let of = |part: &str| {
                name.strip_prefix(part)
                    .is_some_and(|rest| rest.starts_with('.'))
            };
            of(prefix) || OUTPUTS.iter().any(|output| of(output))
        }
    }

    /// Builds the model from its `weights`, which candle converts to
    /// [`Self::dtype`] as it reads them, for a context window of `window`
    /// tokens.
    pub(crate) fn build(&self, weights: &VarBuilder, window: u32) -> candle_core::Result<Model> {
        // A u32 always fits in a usize on the targets we build.
        let window = usize::try_from(window).unwrap_or(usize::MAX);
        Ok(Model::new(Decoder::new(&self.plan, weights, window)?))
    }
}

/// How the weights of the model `config` describes are compressed, or `None`
/// for plain ones: the method it names, or failing that how many bits a
/// weight takes, as the hub's adapter tells it before a download.
fn compression(config: &Value) -> Option<String> {
    let declared = [
        &config["quantization_config"],
        &config["text_config"]["quantization_config"],
    ];
    let method = |one: &&Value| one["quant_method"].as_str().map(str::to_owned);
    let bits = |one: &&Value| one["bits"].as_u64().map(|bits| format!("{bits}-bit"));
    let method = declared.iter().find_map(method);
    method.or_else(|| declared.iter().find_map(bits))
}

#[cfg(test)]
mod tests {
    use libria_domain::AttentionShape;
    use serde_json::json;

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

        assert_eq!(architecture.family.model_type, "qwen2");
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
                sliding: None,
                table_numbers: 0,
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
    fn a_network_that_does_not_write_text_is_refused_by_its_class() {
        for class in ["Qwen2ForSequenceClassification", "DFlash2DraftModel"] {
            let config = TINY_QWEN2.replace("Qwen2ForCausalLM", class);

            assert_eq!(
                Architecture::from_config(&config).unwrap_err(),
                Reason::UnknownArchitecture(class.to_owned()).into()
            );
        }
    }

    #[test]
    fn compressed_weights_are_refused_by_the_name_of_their_method() {
        // Some would load, as plain numbers, and the model write nonsense.
        let refused = |config: Value| Architecture::from_config(&config.to_string()).unwrap_err();
        let mut config: Value = serde_json::from_str(TINY_QWEN2).unwrap();
        config["quantization_config"] = json!({ "quant_method": "fp8" });
        assert_eq!(
            refused(config),
            Reason::UnsupportedQuantization("fp8".to_owned()).into()
        );

        // Beside the settings of the part that writes text.
        let text = json!({ "quantization_config": { "quant_method": "awq" } });
        let config = json!({ "model_type": "mistral3", "text_config": text });
        assert_eq!(
            refused(config),
            Reason::UnsupportedQuantization("awq".to_owned()).into()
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
