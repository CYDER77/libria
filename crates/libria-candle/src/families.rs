//! The families of models this engine runs: a closed list (ADR 0001), read
//! from the `model_type` of a model's `config.json`. Each one says what sets
//! its network apart.

use candle_core::DType;
use libria_application::ports::InferenceError;
use serde_json::{Value, json};

use crate::config::{FULL, LINEAR, SLIDING, TextConfig, needed};
use crate::decoder::plan::{
    AttentionPlan, DeltaPlan, Embedding, ExpertsPlan, FeedForwardPlan, Gate, HeadNorms, LayerPlan,
    Mixer, NormPlace, Norms, Plan, Scoring,
};

/// A family of models, as their `config.json` names it.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Family {
    /// Its name (`model_type`).
    pub(crate) model_type: &'static str,
    /// The class of its network that writes text (`architectures`). Others
    /// score a text, or turn it into numbers.
    pub(crate) class: &'static str,
    /// The type its weights are first converted to when they load.
    pub(crate) dtype: DType,
    /// The plan of its network, from the settings of the part of a model
    /// that writes text.
    pub(crate) plan: fn(&Value) -> Result<Plan, InferenceError>,
}

/// F16 halves the memory of F32; BF16, the type most weights are stored in,
/// runs five times slower on the CPU (ADR 0001). It suits a family, not each
/// of its models: the engine loads one whose numbers outgrow it again in
/// F32.
const USUAL: DType = DType::F16;

/// Gemma's numbers are known to outgrow F16, some only on certain texts,
/// which the short trial of a load would not show.
const GEMMA: DType = DType::F32;

/// Every family this engine runs. A model that also reads images has two
/// names, one with them and one for its text alone: LibrIA runs the text.
pub(crate) const FAMILIES: [Family; 21] = [
    family("qwen2", "Qwen2ForCausalLM", USUAL, qwen2),
    family("qwen3", "Qwen3ForCausalLM", USUAL, qwen3),
    family("qwen3_moe", "Qwen3MoeForCausalLM", USUAL, qwen3_moe),
    family("qwen3_5", "Qwen3_5ForConditionalGeneration", USUAL, qwen3_5),
    family("qwen3_5_text", "Qwen3_5ForCausalLM", USUAL, qwen3_5),
    family(
        "qwen3_5_moe",
        "Qwen3_5MoeForConditionalGeneration",
        USUAL,
        qwen3_5_moe,
    ),
    family(
        "qwen3_5_moe_text",
        "Qwen3_5MoeForCausalLM",
        USUAL,
        qwen3_5_moe,
    ),
    family("llama", "LlamaForCausalLM", USUAL, llama),
    family("mistral", "MistralForCausalLM", USUAL, mistral),
    family("ministral3", "Ministral3ForCausalLM", USUAL, mistral),
    family(
        "mistral3",
        "Mistral3ForConditionalGeneration",
        USUAL,
        mistral,
    ),
    family("mixtral", "MixtralForCausalLM", USUAL, mixtral),
    family("phi3", "Phi3ForCausalLM", USUAL, phi3),
    family("smollm3", "SmolLM3ForCausalLM", USUAL, smollm3),
    family("gemma2", "Gemma2ForCausalLM", GEMMA, gemma2),
    family("gemma3_text", "Gemma3ForCausalLM", GEMMA, gemma3),
    family("gemma3", "Gemma3ForConditionalGeneration", GEMMA, gemma3),
    family("granite", "GraniteForCausalLM", USUAL, granite),
    family("olmo2", "Olmo2ForCausalLM", USUAL, olmo2),
    family("olmo3", "Olmo3ForCausalLM", USUAL, olmo3),
    family(
        "muse_glimmer",
        "MuseGlimmerForConditionalGeneration",
        USUAL,
        muse_glimmer,
    ),
];

const fn family(
    model_type: &'static str,
    class: &'static str,
    dtype: DType,
    plan: fn(&Value) -> Result<Plan, InferenceError>,
) -> Family {
    Family {
        model_type,
        class,
        dtype,
        plan,
    }
}

/// The settings in `text`, for a family whose files say them all.
fn read(text: &Value) -> Result<TextConfig, InferenceError> {
    TextConfig::read(text, json!({}))
}

/// Llama's network, from which the others differ by a few choices.
fn like_llama(config: &TextConfig) -> Result<Plan, InferenceError> {
    let head_size = config.head_size();
    let dense = FeedForwardPlan::Dense {
        // A network of experts has no such size, and sets its own layers.
        size: config.feed_forward_size().unwrap_or(0),
        fused: false,
    };
    Ok(Plan {
        vocabulary: config.vocab_size,
        size: config.hidden_size,
        activation: config.activation(),
        norms: Norms {
            place: NormPlace::Before,
            eps: config.rms_norm_eps,
            eps_after: config.rms_norm_eps,
            centred: false,
            last_centred: false,
        },
        embedding: Embedding::Scaled(1.0),
        attention: AttentionPlan {
            heads: config.num_attention_heads,
            kept_heads: config.kept_heads(),
            head_size,
            scale: (head_size as f64).powf(-0.5),
            softcap: None,
            fused: false,
            norms: HeadNorms::None,
            gate: Gate::None,
        },
        layers: (0..config.num_hidden_layers)
            .map(|_| LayerPlan {
                mixer: LOOKS_AT_ALL,
                feed_forward: dense.clone(),
                added: 1.0,
            })
            .collect(),
        places: vec![config.turning(FULL)?],
        scoring: Scoring {
            factor: 1.0,
            softcap: None,
        },
        trained_context: config.max_position_embeddings,
    })
}

/// An attention that looks at the whole conversation, told the first of the
/// plan's places.
const LOOKS_AT_ALL: Mixer = Mixer::Attention {
    window: None,
    places: Some(0),
};

/// Has the layers `slides` names look only `window` tokens back, for a model
/// that reads longer conversations than that.
fn slide(plan: &mut Plan, window: Option<usize>, slides: impl Fn(usize) -> bool) {
    let window = window.filter(|&window| window < plan.trained_context);
    for (place, layer) in plan.layers.iter_mut().enumerate() {
        if let Mixer::Attention { window: seen, .. } = &mut layer.mixer
            && slides(place)
        {
            *seen = window;
        }
    }
}

/// Whether the layer at `place` is of this `kind`, by the list of the
/// config, or by `usual` when it has none.
fn is_of_kind(config: &TextConfig, kind: &str, place: usize, usual: bool) -> bool {
    match &config.layer_types {
        Some(kinds) => kinds.get(place).is_some_and(|name| name == kind),
        None => usual,
    }
}

fn llama(text: &Value) -> Result<Plan, InferenceError> {
    needed_dense(&read(text)?)
}

/// Llama's network, for a family whose every layer has the usual
/// feed-forward network.
fn needed_dense(config: &TextConfig) -> Result<Plan, InferenceError> {
    config.feed_forward_size()?;
    like_llama(config)
}

/// Alibaba's Qwen2 and Qwen2.5.
fn qwen2(text: &Value) -> Result<Plan, InferenceError> {
    let config = read(text)?;
    let mut plan = needed_dense(&config)?;
    // Some layers of a model trained to look only so far back look at
    // everything: the engine opens the window all of them read.
    if let (Some(true), Some(window)) = (config.use_sliding_window, config.sliding_window) {
        plan.trained_context = plan.trained_context.min(window);
    }
    Ok(plan)
}

/// Qwen3: Qwen2 with a norm on the queries and the keys.
fn qwen3(text: &Value) -> Result<Plan, InferenceError> {
    let mut plan = qwen2(text)?;
    plan.attention.norms = HeadNorms::PerHead { centred: false };
    Ok(plan)
}

/// Qwen3's networks of experts, such as Qwen3-30B-A3B and Qwen3-Coder.
fn qwen3_moe(text: &Value) -> Result<Plan, InferenceError> {
    let config = read(text)?;
    let experts = experts(&config)?;
    let mut plan = like_llama(&config)?;
    plan.attention.norms = HeadNorms::PerHead { centred: false };
    let step = config.decoder_sparse_step.unwrap_or(1).max(1);
    let dense = config.mlp_only_layers.unwrap_or_default();
    for (place, layer) in plan.layers.iter_mut().enumerate() {
        if !dense.contains(&place) && (place + 1).is_multiple_of(step) {
            layer.feed_forward = FeedForwardPlan::Experts(ExpertsPlan {
                whole: config.norm_topk_prob.unwrap_or(false),
                ..experts
            });
        }
    }
    Ok(plan)
}

/// The experts of a model, which share out each token whole.
fn experts(config: &TextConfig) -> Result<ExpertsPlan, InferenceError> {
    Ok(ExpertsPlan {
        experts: needed(config.num_experts, "num_experts")?,
        chosen: needed(config.num_experts_per_tok, "num_experts_per_tok")?,
        size: match config.moe_intermediate_size {
            Some(size) => size,
            None => config.feed_forward_size()?,
        },
        whole: true,
        shared: None,
        named_as_mixtral: false,
    })
}

/// Qwen3.5, whose network Qwen3.6 and Qwen3.8 share: most layers have a
/// table of fixed size in place of an attention.
fn qwen3_5(text: &Value) -> Result<Plan, InferenceError> {
    let config = read(text)?;
    config.feed_forward_size()?;
    hybrid(&config)
}

/// The same with experts.
fn qwen3_5_moe(text: &Value) -> Result<Plan, InferenceError> {
    let config = read(text)?;
    let experts = ExpertsPlan {
        shared: Some(needed(
            config.shared_expert_intermediate_size,
            "shared_expert_intermediate_size",
        )?),
        ..experts(&config)?
    };
    let mut plan = hybrid(&config)?;
    for layer in &mut plan.layers {
        layer.feed_forward = FeedForwardPlan::Experts(experts);
    }
    Ok(plan)
}

fn hybrid(config: &TextConfig) -> Result<Plan, InferenceError> {
    let mut plan = like_llama(config)?;
    plan.norms.centred = true;
    plan.norms.last_centred = true;
    plan.attention.norms = HeadNorms::PerHead { centred: true };
    plan.attention.gate = Gate::WithQueries;
    let delta = Mixer::Delta(DeltaPlan {
        key_heads: needed(config.linear_num_key_heads, "linear_num_key_heads")?,
        value_heads: needed(config.linear_num_value_heads, "linear_num_value_heads")?,
        key_size: needed(config.linear_key_head_dim, "linear_key_head_dim")?,
        value_size: needed(config.linear_value_head_dim, "linear_value_head_dim")?,
        taps: needed(config.linear_conv_kernel_dim, "linear_conv_kernel_dim")?,
    });
    let interval = config.full_attention_interval.unwrap_or(4).max(1);
    for (place, layer) in plan.layers.iter_mut().enumerate() {
        if is_of_kind(config, LINEAR, place, !(place + 1).is_multiple_of(interval)) {
            layer.mixer = delta.clone();
        }
    }
    Ok(plan)
}

/// Mistral's models, whose first ones look only so far back. Ministral 3
/// differs by its places alone.
fn mistral(text: &Value) -> Result<Plan, InferenceError> {
    let config = read(text)?;
    let mut plan = needed_dense(&config)?;
    slide(&mut plan, config.sliding_window, |_| true);
    Ok(plan)
}

fn mixtral(text: &Value) -> Result<Plan, InferenceError> {
    let config = TextConfig::read(text, json!({"rope_theta": 1_000_000.0}))?;
    let experts = ExpertsPlan {
        named_as_mixtral: true,
        ..experts(&config)?
    };
    let mut plan = like_llama(&config)?;
    slide(&mut plan, config.sliding_window, |_| true);
    for layer in &mut plan.layers {
        layer.feed_forward = FeedForwardPlan::Experts(experts);
    }
    Ok(plan)
}

/// Microsoft's Phi-3, Phi-3.5 and Phi-4: Llama with fused matrices.
fn phi3(text: &Value) -> Result<Plan, InferenceError> {
    let config = read(text)?;
    let mut plan = like_llama(&config)?;
    plan.attention.fused = true;
    let dense = FeedForwardPlan::Dense {
        size: config.feed_forward_size()?,
        fused: true,
    };
    for layer in &mut plan.layers {
        layer.feed_forward = dense.clone();
    }
    slide(&mut plan, config.sliding_window, |_| true);
    Ok(plan)
}

/// Hugging Face's SmolLM3: Llama with a layer out of four told no place.
fn smollm3(text: &Value) -> Result<Plan, InferenceError> {
    let config = TextConfig::read(text, json!({"rope_theta": 2_000_000.0}))?;
    let mut plan = needed_dense(&config)?;
    let interval = config.no_rope_layer_interval.unwrap_or(4).max(1);
    for (place, layer) in plan.layers.iter_mut().enumerate() {
        let told = match &config.no_rope_layers {
            Some(told) => told.get(place) != Some(&0),
            None => !(place + 1).is_multiple_of(interval),
        };
        if let (false, Mixer::Attention { places, .. }) = (told, &mut layer.mixer) {
            *places = None;
        }
    }
    Ok(plan)
}

/// What Gemma 2 and Gemma 3 share.
fn like_gemma(config: &TextConfig) -> Result<Plan, InferenceError> {
    let mut plan = needed_dense(config)?;
    plan.norms = Norms {
        place: NormPlace::Around,
        centred: true,
        last_centred: true,
        ..plan.norms
    };
    plan.embedding = Embedding::Scaled((config.hidden_size as f64).sqrt());
    if let Some(size) = config.query_pre_attn_scalar {
        plan.attention.scale = size.powf(-0.5);
    }
    plan.attention.softcap = config.attn_logit_softcapping;
    plan.scoring.softcap = config.final_logit_softcapping;
    Ok(plan)
}

/// Google's Gemma 2: every other layer looks only so far back.
fn gemma2(text: &Value) -> Result<Plan, InferenceError> {
    let config = TextConfig::read(
        text,
        json!({"hidden_activation": "gelu_pytorch_tanh", "query_pre_attn_scalar": 256}),
    )?;
    let mut plan = like_gemma(&config)?;
    slide(&mut plan, config.sliding_window, |place| {
        is_of_kind(&config, SLIDING, place, place.is_multiple_of(2))
    });
    Ok(plan)
}

/// Google's Gemma 3: most layers look only so far back, and are told the
/// places in their own way. Google's files leave out the settings that have
/// the value transformers gives them.
fn gemma3(text: &Value) -> Result<Plan, InferenceError> {
    let config = TextConfig::read(
        text,
        json!({
            "vocab_size": 262_208,
            "num_attention_heads": 8,
            "num_key_value_heads": 4,
            "head_dim": 256,
            "max_position_embeddings": 131_072,
            "rms_norm_eps": 1e-6,
            "hidden_activation": "gelu_pytorch_tanh",
            "query_pre_attn_scalar": 256,
            "rope_theta": 1_000_000.0,
            "rope_local_base_freq": 10_000.0,
            "sliding_window": 4_096,
        }),
    )?;
    let mut plan = like_gemma(&config)?;
    plan.attention.norms = HeadNorms::PerHead { centred: true };
    let pattern = config.sliding_window_pattern.unwrap_or(6).max(1);
    let slides = |place: usize| {
        is_of_kind(
            &config,
            SLIDING,
            place,
            !(place + 1).is_multiple_of(pattern),
        )
    };
    slide(&mut plan, config.sliding_window, slides);
    plan.places.push(config.sliding_turning()?);
    second_places(&mut plan, slides);
    Ok(plan)
}

/// Tells the layers `slides` names the second of the plan's places.
fn second_places(plan: &mut Plan, slides: impl Fn(usize) -> bool) {
    for (place, layer) in plan.layers.iter_mut().enumerate() {
        if let (true, Mixer::Attention { places, .. }) = (slides(place), &mut layer.mixer) {
            *places = Some(1);
        }
    }
}

/// IBM's Granite 3: Llama with multipliers.
fn granite(text: &Value) -> Result<Plan, InferenceError> {
    let config = read(text)?;
    let mut plan = needed_dense(&config)?;
    plan.embedding = Embedding::Scaled(config.embedding_multiplier.unwrap_or(1.0));
    plan.attention.scale = config.attention_multiplier.unwrap_or(1.0);
    for layer in &mut plan.layers {
        layer.added = config.residual_multiplier.unwrap_or(1.0);
    }
    plan.scoring.factor = config.logits_scaling.unwrap_or(1.0).recip();
    Ok(plan)
}

/// AI2's OLMo 2: Llama with its norms after each part of a layer.
fn olmo2(text: &Value) -> Result<Plan, InferenceError> {
    like_olmo2(&read(text)?)
}

fn like_olmo2(config: &TextConfig) -> Result<Plan, InferenceError> {
    let mut plan = needed_dense(config)?;
    plan.norms.place = NormPlace::After;
    plan.attention.norms = HeadNorms::AllHeads;
    Ok(plan)
}

/// OLMo 3: three layers out of four look only so far back, and are told the
/// places as before they were stretched.
fn olmo3(text: &Value) -> Result<Plan, InferenceError> {
    let config = TextConfig::read(text, json!({"rope_theta": 500_000.0}))?;
    let mut plan = like_olmo2(&config)?;
    let slides = |place: usize| is_of_kind(&config, SLIDING, place, !(place + 1).is_multiple_of(4));
    slide(&mut plan, config.sliding_window, slides);
    plan.places.push(config.sliding_turning()?);
    second_places(&mut plan, slides);
    Ok(plan)
}

/// Meta's Muse Glimmer: Gemma's norms, a gate on what each head sees, and
/// one layer out of four that looks at everything and is told no place.
fn muse_glimmer(text: &Value) -> Result<Plan, InferenceError> {
    let config = read(text)?;
    let mut plan = needed_dense(&config)?;
    plan.norms = Norms {
        place: NormPlace::Around,
        eps_after: config.post_norm_eps.unwrap_or(config.rms_norm_eps),
        centred: true,
        ..plan.norms
    };
    plan.embedding = Embedding::Normed;
    plan.attention.norms = HeadNorms::Unweighted {
        queries: needed(config.qk_scale_factor, "qk_scale_factor")?,
    };
    plan.attention.gate = Gate::Own;
    slide(&mut plan, config.sliding_window, |place| {
        is_of_kind(&config, SLIDING, place, false)
    });
    let speeds = config.layer_rope_theta.clone().unwrap_or_default();
    for (place, layer) in plan.layers.iter_mut().enumerate() {
        if let (Some(0.0), Mixer::Attention { places, .. }) =
            (speeds.get(place).copied(), &mut layer.mixer)
        {
            *places = None;
        }
    }
    plan.scoring = Scoring {
        factor: config.output_multiplier.unwrap_or(1.0),
        softcap: config.final_logit_softcapping,
    };
    Ok(plan)
}

#[cfg(test)]
mod tests {
    // The scores of each family's network are compared with transformers' in
    // reference.rs. Here, what its small models do not show.
    use super::*;
    use crate::places::Stretch;

    /// The settings every family needs, with these ones over them.
    fn config(settings: Value) -> Value {
        let mut config = json!({
            "vocab_size": 300,
            "hidden_size": 16,
            "intermediate_size": 32,
            "num_hidden_layers": 8,
            "num_attention_heads": 4,
            "max_position_embeddings": 32_768,
            "rms_norm_eps": 1e-6,
        });
        for (name, value) in settings.as_object().unwrap() {
            config[name] = value.clone();
        }
        config
    }

    /// How far back each layer looks.
    fn windows(plan: &Plan) -> Vec<Option<usize>> {
        let window = |layer: &LayerPlan| match layer.mixer {
            Mixer::Attention { window, .. } => window,
            Mixer::Delta(_) => panic!("not an attention"),
        };
        plan.layers.iter().map(window).collect()
    }

    #[test]
    fn a_model_that_never_reads_further_than_it_looks_back_looks_at_everything() {
        // Phi-4-mini's window, longer than its longest conversation.
        let phi4_mini = config(json!({ "sliding_window": 262_144 }));
        assert_eq!(windows(&phi3(&phi4_mini).unwrap()), [None; 8]);

        // Mistral 7B's first version, then the next ones.
        let first = config(json!({ "sliding_window": 4_096 }));
        assert_eq!(windows(&mistral(&first).unwrap()), [Some(4_096); 8]);
        let next = config(json!({ "sliding_window": null }));
        assert_eq!(windows(&mistral(&next).unwrap()), [None; 8]);
    }

    #[test]
    fn gemma_3_is_read_though_its_files_leave_out_most_settings() {
        // The whole `text_config` of the model of 4 billion weights.
        let text = json!({
            "hidden_size": 2_560,
            "intermediate_size": 10_240,
            "model_type": "gemma3_text",
            "num_hidden_layers": 34,
            "rope_scaling": { "factor": 8.0, "rope_type": "linear" },
            "sliding_window": 1_024,
        });

        let plan = gemma3(&text).unwrap();

        assert_eq!((plan.vocabulary, plan.trained_context), (262_208, 131_072));
        let AttentionPlan {
            heads,
            kept_heads,
            head_size,
            scale,
            ..
        } = plan.attention;
        assert_eq!((heads, kept_heads, head_size), (8, 4, 256));
        assert!((scale - 1.0 / 16.0).abs() < 1e-12);
        // One layer out of six looks at everything, in its own places.
        let windows = windows(&plan);
        assert_eq!(windows.iter().filter(|window| window.is_none()).count(), 5);
        assert_eq!(windows[4..7], [Some(1_024), None, Some(1_024)]);
        let [full, sliding] = plan.places.as_slice() else {
            panic!("{:?}", plan.places)
        };
        assert_eq!((full.theta, sliding.theta), (1_000_000.0, 10_000.0));
        assert!(matches!(full.stretch, Stretch::Linear { .. }), "{full:?}");
        assert!(matches!(sliding.stretch, Stretch::None), "{sliding:?}");
    }

    #[test]
    fn three_layers_of_qwen3_5_out_of_four_have_a_table() {
        let plan = qwen3_5(&config(json!({
            "linear_conv_kernel_dim": 4,
            "linear_key_head_dim": 4,
            "linear_value_head_dim": 4,
            "linear_num_key_heads": 4,
            "linear_num_value_heads": 4,
        })))
        .unwrap();

        let tables: Vec<bool> = plan
            .layers
            .iter()
            .map(|layer| matches!(layer.mixer, Mixer::Delta(_)))
            .collect();
        assert_eq!(
            tables,
            [true, true, true, false, true, true, true, false],
            "from the interval alone, without a list of layers"
        );
        let memory = plan.attention_memory();
        assert_eq!(memory.kept.layers, 2);
        assert_eq!(memory.table_numbers, 6 * 4 * 4 * 4);
    }

    #[test]
    fn a_way_to_stretch_the_places_nobody_knows_is_refused_rather_than_ignored() {
        let config = config(json!({ "rope_scaling": { "rope_type": "spiral", "factor": 2.0 } }));

        assert!(matches!(
            llama(&config),
            Err(InferenceError::EngineFailure(text)) if text.contains("spiral")
        ));
    }

    #[test]
    fn a_missing_setting_is_named() {
        let missing = |plan: fn(&Value) -> Result<Plan, InferenceError>| {
            let Err(InferenceError::EngineFailure(text)) = plan(&config(json!({}))) else {
                panic!("expected a refusal")
            };
            text
        };

        assert!(missing(qwen3_moe).contains("num_experts"));
        assert!(missing(qwen3_5).contains("linear_num_key_heads"));
        assert!(missing(muse_glimmer).contains("qk_scale_factor"));
    }
}
