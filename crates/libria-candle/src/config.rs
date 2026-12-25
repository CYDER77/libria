//! Reads the settings of a model's network from its `config.json`: one set
//! of names, which nearly every family shares, and what each leaves out.

use candle_nn::Activation;
use libria_application::ports::InferenceError;
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::Value;

use crate::errors::failure;
use crate::folder::CONFIG;
use crate::places::{LongRope, Stretch, Turning};

/// The names of the kinds of layers in `layer_types`.
pub(crate) const FULL: &str = "full_attention";
pub(crate) const SLIDING: &str = "sliding_attention";
pub(crate) const LINEAR: &str = "linear_attention";

/// What a model's `config.json` says of the network that writes text. A
/// setting no family can do without is not an `Option`; the others have the
/// value their family gives them when they are missing.
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct TextConfig {
    pub(crate) vocab_size: usize,
    pub(crate) hidden_size: usize,
    /// The size inside the feed-forward layers.
    intermediate_size: Option<usize>,
    pub(crate) num_hidden_layers: usize,
    pub(crate) num_attention_heads: usize,
    num_key_value_heads: Option<usize>,
    head_dim: Option<usize>,
    pub(crate) max_position_embeddings: usize,
    pub(crate) rms_norm_eps: f64,
    // Gemma writes one, the other, or both; then the second counts.
    hidden_act: Option<Activation>,
    hidden_activation: Option<Activation>,

    pub(crate) sliding_window: Option<usize>,
    pub(crate) use_sliding_window: Option<bool>,
    /// The kind of each layer.
    pub(crate) layer_types: Option<Vec<String>>,
    /// One layer in how many looks at the whole conversation.
    pub(crate) sliding_window_pattern: Option<usize>,
    pub(crate) full_attention_interval: Option<usize>,

    rope_theta: Option<f64>,
    /// The speed of the layers that look only so far back (Gemma 3).
    pub(crate) rope_local_base_freq: Option<f64>,
    partial_rotary_factor: Option<f64>,
    original_max_position_embeddings: Option<usize>,
    rope_scaling: Option<Value>,
    /// Newer files hold here what the settings above say.
    rope_parameters: Option<Value>,
    /// The layers that are told no place: 0 in either list, or one in so
    /// many.
    pub(crate) no_rope_layers: Option<Vec<usize>>,
    pub(crate) no_rope_layer_interval: Option<usize>,
    pub(crate) layer_rope_theta: Option<Vec<f64>>,

    pub(crate) query_pre_attn_scalar: Option<f64>,
    pub(crate) attn_logit_softcapping: Option<f64>,
    pub(crate) final_logit_softcapping: Option<f64>,
    pub(crate) embedding_multiplier: Option<f64>,
    pub(crate) attention_multiplier: Option<f64>,
    pub(crate) residual_multiplier: Option<f64>,
    pub(crate) logits_scaling: Option<f64>,
    pub(crate) output_multiplier: Option<f64>,
    pub(crate) qk_scale_factor: Option<f64>,
    pub(crate) post_norm_eps: Option<f64>,

    #[serde(alias = "num_local_experts")]
    pub(crate) num_experts: Option<usize>,
    pub(crate) num_experts_per_tok: Option<usize>,
    pub(crate) moe_intermediate_size: Option<usize>,
    pub(crate) shared_expert_intermediate_size: Option<usize>,
    pub(crate) norm_topk_prob: Option<bool>,
    pub(crate) decoder_sparse_step: Option<usize>,
    pub(crate) mlp_only_layers: Option<Vec<usize>>,

    pub(crate) linear_conv_kernel_dim: Option<usize>,
    pub(crate) linear_key_head_dim: Option<usize>,
    pub(crate) linear_value_head_dim: Option<usize>,
    pub(crate) linear_num_key_heads: Option<usize>,
    pub(crate) linear_num_value_heads: Option<usize>,
}

impl TextConfig {
    /// The settings in `config`, with those of `defaults` where it is
    /// silent.
    pub(crate) fn read(config: &Value, defaults: Value) -> Result<Self, InferenceError> {
        let mut settings = defaults;
        if let (Some(all), Some(said)) = (settings.as_object_mut(), config.as_object()) {
            all.extend(said.clone());
            read_as(settings)
        } else {
            read_as(config.clone())
        }
    }

    /// The size inside the feed-forward layers.
    pub(crate) fn feed_forward_size(&self) -> Result<usize, InferenceError> {
        needed(self.intermediate_size, "intermediate_size")
    }

    /// How many heads have a key and a value of their own.
    pub(crate) fn kept_heads(&self) -> usize {
        self.num_key_value_heads.unwrap_or(self.num_attention_heads)
    }

    /// How many numbers a head works on: an even share, unless told.
    pub(crate) fn head_size(&self) -> usize {
        self.head_dim.unwrap_or_else(|| {
            self.hidden_size
                .checked_div(self.num_attention_heads)
                .unwrap_or(0)
        })
    }

    pub(crate) fn activation(&self) -> Activation {
        self.hidden_activation
            .or(self.hidden_act)
            .unwrap_or(Activation::Silu)
    }

    /// How the layers of this kind (`layer_types`) are told the place of a
    /// token. A way this engine does not know is refused: the model would
    /// write nonsense.
    pub(crate) fn turning(&self, kind: &str) -> Result<Turning, InferenceError> {
        let mut settings = self
            .rope_parameters
            .as_ref()
            .or(self.rope_scaling.as_ref())
            .unwrap_or(&Value::Null);
        // Some files have settings for each kind of layer.
        if settings.get(FULL).is_some() || settings.get(SLIDING).is_some() {
            settings = settings.get(kind).unwrap_or(&Value::Null);
        }
        let rope: Rope = if settings.is_null() {
            Rope::default()
        } else {
            read_as(settings.clone())?
        };
        let share = rope
            .partial_rotary_factor
            .or(self.partial_rotary_factor)
            .unwrap_or(1.0);
        Ok(Turning {
            theta: rope.rope_theta.or(self.rope_theta).unwrap_or(10_000.0),
            size: (self.head_size() as f64 * share) as usize,
            query_growth: rope
                .llama_4_scaling_beta
                .map(|growth| (growth, rope.original(self))),
            stretch: rope.stretch(self)?,
        })
    }

    /// The same for the layers that look only so far back, in a family that
    /// tells them the places in their own way: at their own speed, if they
    /// have one, and never stretched.
    pub(crate) fn sliding_turning(&self) -> Result<Turning, InferenceError> {
        let both = self.rope_parameters.as_ref();
        if both.is_some_and(|both| both.get(SLIDING).is_some()) {
            return self.turning(SLIDING);
        }
        let full = self.turning(FULL)?;
        Ok(Turning {
            theta: self.rope_local_base_freq.unwrap_or(full.theta),
            stretch: Stretch::None,
            ..full
        })
    }
}

/// How the places of the tokens are told ("rotary position embeddings"),
/// under the names of `rope_parameters`, or of `rope_scaling` before.
#[derive(Debug, Default, Deserialize)]
struct Rope {
    rope_type: Option<String>,
    /// The name of `rope_type` in older files.
    #[serde(rename = "type")]
    old_type: Option<String>,
    rope_theta: Option<f64>,
    partial_rotary_factor: Option<f64>,
    factor: Option<f64>,
    original_max_position_embeddings: Option<usize>,
    low_freq_factor: Option<f64>,
    high_freq_factor: Option<f64>,
    beta_fast: Option<f64>,
    beta_slow: Option<f64>,
    mscale: Option<f64>,
    mscale_all_dim: Option<f64>,
    attention_factor: Option<f64>,
    short_factor: Option<Vec<f64>>,
    long_factor: Option<Vec<f64>>,
    llama_4_scaling_beta: Option<f64>,
}

impl Rope {
    /// The length of the conversations the model was first trained on,
    /// before its places were stretched.
    fn original(&self, config: &TextConfig) -> usize {
        self.original_max_position_embeddings
            .or(config.original_max_position_embeddings)
            .unwrap_or(config.max_position_embeddings)
    }

    /// How many times longer the conversations became.
    fn factor(&self, config: &TextConfig) -> f64 {
        self.factor.unwrap_or_else(|| {
            config.max_position_embeddings as f64 / self.original(config).max(1) as f64
        })
    }

    fn stretch(self, config: &TextConfig) -> Result<Stretch, InferenceError> {
        let kind = self.rope_type.as_deref().or(self.old_type.as_deref());
        let factor = self.factor(config);
        let original = self.original(config);
        match kind {
            // "mrope" gives images places of their own: a text has the usual
            // ones. "dynamic" changes them past what the model was trained
            // on, which no window reaches.
            None | Some("default" | "mrope" | "dynamic") => Ok(Stretch::None),
            Some("linear") => Ok(Stretch::Linear { factor }),
            Some("llama3") => Ok(Stretch::Llama3 {
                factor,
                low: needed(self.low_freq_factor, "low_freq_factor")?,
                high: needed(self.high_freq_factor, "high_freq_factor")?,
                original,
            }),
            Some("yarn") => Ok(Stretch::Yarn {
                factor,
                fast: self.beta_fast.unwrap_or(32.0),
                slow: self.beta_slow.unwrap_or(1.0),
                original,
                strength: self.attention_factor.unwrap_or_else(|| {
                    match (self.mscale, self.mscale_all_dim) {
                        (Some(one), Some(all)) if one != 0.0 && all != 0.0 => {
                            yarn_strength(factor, one) / yarn_strength(factor, all)
                        }
                        _ => yarn_strength(factor, 1.0),
                    }
                }),
            }),
            // "su" is the name Phi-3's first files gave it.
            Some("longrope" | "su") => Ok(Stretch::LongRope(LongRope {
                short: needed(self.short_factor, "short_factor")?,
                long: needed(self.long_factor, "long_factor")?,
                original,
                strength: self.attention_factor.unwrap_or(if factor <= 1.0 {
                    1.0
                } else {
                    (1.0 + factor.ln() / (original as f64).ln()).sqrt()
                }),
            })),
            Some(other) => Err(InferenceError::EngineFailure(format!(
                "{CONFIG} places the tokens in a way this engine does not know: {other:?}"
            ))),
        }
    }
}

fn yarn_strength(factor: f64, scale: f64) -> f64 {
    if factor <= 1.0 {
        1.0
    } else {
        0.1 * scale * factor.ln() + 1.0
    }
}

/// The `setting` called `name`, which this model's family cannot do without.
pub(crate) fn needed<T>(setting: Option<T>, name: &str) -> Result<T, InferenceError> {
    setting.ok_or_else(|| {
        failure(
            &format!("{CONFIG} cannot be read"),
            format!("missing {name}"),
        )
    })
}

/// Reads `settings`, a part of `config.json`, as a `T`.
pub(crate) fn read_as<T: DeserializeOwned>(settings: Value) -> Result<T, InferenceError> {
    serde_json::from_value(settings)
        .map_err(|error| failure(&format!("{CONFIG} cannot be read"), error))
}
