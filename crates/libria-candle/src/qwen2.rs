//! The Qwen2 network, after candle's own (candle-transformers 0.11.1,
//! `models/qwen2.rs`, MIT or Apache-2.0), changed in two places for the long
//! context windows LibrIA opens:
//!
//! - a conversation can be read in several blocks whatever the type of the
//!   weights. candle's mask fails on the second block unless they are in F32;
//!   and reading a long conversation in one block takes memory that grows
//!   with the square of its length: 15 GiB for 16,384 tokens of
//!   Qwen2.5-0.5B.
//! - the place of each token is computed in F32. candle does it in the type
//!   of the weights, and F16 holds whole numbers up to 2,048 only: further
//!   on, neighbours get the same place, and the model loses their order.
//!
//! A workaround: to drop once candle does both. A test compares the two.

use candle_core::{D, DType, Device, Result, Tensor};
use candle_nn::{Activation, Embedding, Linear, Module, RmsNorm, VarBuilder};
use candle_transformers::models::qwen2::Config;
use candle_transformers::utils::repeat_kv;

/// A Qwen2 network, with what it keeps of the conversation it has read.
#[derive(Debug)]
pub(crate) struct Qwen2 {
    embeddings: Embedding,
    places: Places,
    layers: Vec<Layer>,
    norm: RmsNorm,
    output: Linear,
}

impl Qwen2 {
    /// The network `config` describes, with these `weights`.
    pub(crate) fn new(config: &Config, weights: VarBuilder) -> Result<Self> {
        let (vocabulary, size) = (config.vocab_size, config.hidden_size);
        let network = weights.pp("model");
        let embeddings = candle_nn::embedding(vocabulary, size, network.pp("embed_tokens"))?;
        let layers = (0..config.num_hidden_layers)
            .map(|layer| Layer::new(config, network.pp("layers").pp(layer)))
            .collect::<Result<_>>()?;
        // A model without an output layer scores with its embeddings.
        let output = if weights.contains_tensor("lm_head.weight") {
            candle_nn::linear_no_bias(size, vocabulary, weights.pp("lm_head"))?
        } else {
            Linear::new(embeddings.embeddings().clone(), None)
        };
        Ok(Self {
            places: Places::new(config, weights.dtype(), weights.device())?,
            norm: candle_nn::rms_norm(size, config.rms_norm_eps, network.pp("norm"))?,
            embeddings,
            layers,
            output,
        })
    }

    /// The score of each token of the vocabulary to come after `tokens`, one
    /// row of them, the first at `position` in the conversation: after those
    /// it has read already, which it remembers.
    pub(crate) fn next_token_scores(&mut self, tokens: &Tensor, position: usize) -> Result<Tensor> {
        let count = tokens.dim(1)?;
        let mut read = self.embeddings.forward(tokens)?;
        let places = self.places.of(position, count)?;
        let before = self.kept_tokens()?;
        let hidden = hidden_ahead(count, before, read.dtype(), read.device())?;
        for layer in &mut self.layers {
            read = layer.forward(&read, &places, hidden.as_ref())?;
        }
        read.narrow(1, count.saturating_sub(1), 1)?
            .apply(&self.norm)?
            .apply(&self.output)?
            .flatten_all()
    }

    /// How many tokens it remembers.
    fn kept_tokens(&self) -> Result<usize> {
        let first = self
            .layers
            .first()
            .and_then(|layer| layer.attention.kept.as_ref());
        first.map_or(Ok(0), |(keys, _)| keys.dim(2))
    }

    /// Forgets the conversation, which frees the memory it took.
    pub(crate) fn forget(&mut self) {
        for layer in &mut self.layers {
            layer.attention.kept = None;
        }
    }
}

/// What hides from each of `count` tokens those that come after it in the
/// same block, added to its scores of the others: nothing for the `before`
/// tokens read earlier. A token read alone has nothing to be hidden from.
fn hidden_ahead(
    count: usize,
    before: usize,
    dtype: DType,
    device: &Device,
) -> Result<Option<Tensor>> {
    if count <= 1 {
        return Ok(None);
    }
    let hidden: Vec<f32> = (0..count)
        .flat_map(|reader| {
            (0..before + count).map(move |read| {
                if read > before + reader {
                    f32::NEG_INFINITY
                } else {
                    0.0
                }
            })
        })
        .collect();
    Tensor::from_vec(hidden, (count, before + count), device)?
        .to_dtype(dtype)
        .map(Some)
}

/// Where each token stands in the conversation, as the angles by which its
/// keys and queries are turned (rotary position embeddings).
#[derive(Debug)]
struct Places {
    cos: Tensor,
    sin: Tensor,
}

impl Places {
    fn new(config: &Config, dtype: DType, device: &Device) -> Result<Self> {
        let head_size = config.hidden_size / config.num_attention_heads;
        let speeds: Vec<f32> = (0..head_size)
            .step_by(2)
            .map(|pair| config.rope_theta.powf(-(pair as f64) / head_size as f64) as f32)
            .collect();
        let speeds = Tensor::new(speeds, device)?.unsqueeze(0)?;
        let places = (0..config.max_position_embeddings).map(|place| place as f32);
        let places = Tensor::from_iter(places, device)?.unsqueeze(1)?;
        // In F32, and only then in the type of the weights: see the module.
        let angles = places.matmul(&speeds)?;
        Ok(Self {
            cos: angles.cos()?.to_dtype(dtype)?,
            sin: angles.sin()?.to_dtype(dtype)?,
        })
    }

    /// Those of `count` tokens from `position`.
    fn of(&self, position: usize, count: usize) -> Result<Self> {
        Ok(Self {
            cos: self.cos.narrow(0, position, count)?,
            sin: self.sin.narrow(0, position, count)?,
        })
    }

    fn turn(&self, heads: &Tensor) -> Result<Tensor> {
        candle_nn::rotary_emb::rope(&heads.contiguous()?, &self.cos, &self.sin)
    }
}

#[derive(Debug)]
struct Layer {
    attention: Attention,
    feed_forward: FeedForward,
    attention_norm: RmsNorm,
    feed_forward_norm: RmsNorm,
}

impl Layer {
    fn new(config: &Config, weights: VarBuilder) -> Result<Self> {
        let norm =
            |name| candle_nn::rms_norm(config.hidden_size, config.rms_norm_eps, weights.pp(name));
        Ok(Self {
            attention: Attention::new(config, weights.pp("self_attn"))?,
            feed_forward: FeedForward::new(config, weights.pp("mlp"))?,
            attention_norm: norm("input_layernorm")?,
            feed_forward_norm: norm("post_attention_layernorm")?,
        })
    }

    fn forward(
        &mut self,
        read: &Tensor,
        places: &Places,
        hidden: Option<&Tensor>,
    ) -> Result<Tensor> {
        let normed = read.apply(&self.attention_norm)?;
        let read = (self.attention.forward(&normed, places, hidden)? + read)?;
        let normed = read.apply(&self.feed_forward_norm)?;
        &read + self.feed_forward.forward(&normed)?
    }
}

#[derive(Debug)]
struct FeedForward {
    gate: Linear,
    up: Linear,
    down: Linear,
    activation: Activation,
}

impl FeedForward {
    fn new(config: &Config, weights: VarBuilder) -> Result<Self> {
        let (size, inner) = (config.hidden_size, config.intermediate_size);
        Ok(Self {
            gate: candle_nn::linear_no_bias(size, inner, weights.pp("gate_proj"))?,
            up: candle_nn::linear_no_bias(size, inner, weights.pp("up_proj"))?,
            down: candle_nn::linear_no_bias(inner, size, weights.pp("down_proj"))?,
            activation: config.hidden_act,
        })
    }

    fn forward(&self, read: &Tensor) -> Result<Tensor> {
        let gate = read.apply(&self.gate)?.apply(&self.activation)?;
        (gate * read.apply(&self.up)?)?.apply(&self.down)
    }
}

#[derive(Debug)]
struct Attention {
    query: Linear,
    key: Linear,
    value: Linear,
    output: Linear,
    heads: usize,
    /// How many heads have a key and a value of their own; the others share
    /// them.
    kept_heads: usize,
    head_size: usize,
    /// The keys and the values of the conversation read so far.
    kept: Option<(Tensor, Tensor)>,
}

impl Attention {
    fn new(config: &Config, weights: VarBuilder) -> Result<Self> {
        let size = config.hidden_size;
        let (heads, kept_heads) = (config.num_attention_heads, config.num_key_value_heads);
        let head_size = size / heads;
        let all = heads * head_size;
        let shared = kept_heads * head_size;
        Ok(Self {
            query: candle_nn::linear(size, all, weights.pp("q_proj"))?,
            key: candle_nn::linear(size, shared, weights.pp("k_proj"))?,
            value: candle_nn::linear(size, shared, weights.pp("v_proj"))?,
            output: candle_nn::linear_no_bias(all, size, weights.pp("o_proj"))?,
            heads,
            kept_heads,
            head_size,
            kept: None,
        })
    }

    fn forward(
        &mut self,
        read: &Tensor,
        places: &Places,
        hidden: Option<&Tensor>,
    ) -> Result<Tensor> {
        let (rows, count, _) = read.dims3()?;
        let split = |all: Tensor, heads: usize| {
            all.reshape((rows, count, heads, self.head_size))?
                .transpose(1, 2)
        };
        let query = places.turn(&split(read.apply(&self.query)?, self.heads)?)?;
        let key = places.turn(&split(read.apply(&self.key)?, self.kept_heads)?)?;
        let value = split(read.apply(&self.value)?, self.kept_heads)?;
        let (keys, values) = match &self.kept {
            None => (key, value),
            Some((keys, values)) => (
                Tensor::cat(&[keys, &key], 2)?,
                Tensor::cat(&[values, &value], 2)?,
            ),
        };
        self.kept = Some((keys.clone(), values.clone()));

        let sharing = self.heads / self.kept_heads;
        let keys = repeat_kv(keys, sharing)?.contiguous()?;
        let values = repeat_kv(values, sharing)?.contiguous()?;
        let scale = (self.head_size as f64).sqrt().recip();
        let scores = (query.matmul(&keys.transpose(2, 3)?)? * scale)?;
        let scores = match hidden {
            None => scores,
            Some(hidden) => scores.broadcast_add(hidden)?,
        };
        candle_nn::ops::softmax_last_dim(&scores)?
            .matmul(&values)?
            .transpose(1, 2)?
            .flatten_from(D::Minus2)?
            .apply(&self.output)
    }
}

#[cfg(test)]
mod tests {
    use candle_nn::VarMap;
    use candle_transformers::models::qwen2::ModelForCausalLM;

    use super::*;

    /// A network of 2 layers, its 4 heads sharing 2 keys and values.
    fn config() -> Config {
        Config {
            vocab_size: 50,
            hidden_size: 32,
            intermediate_size: 64,
            num_hidden_layers: 2,
            num_attention_heads: 4,
            num_key_value_heads: 2,
            max_position_embeddings: 32_768,
            sliding_window: 32_768,
            max_window_layers: 2,
            tie_word_embeddings: false,
            rope_theta: 1_000_000.0,
            rms_norm_eps: 1e-6,
            use_sliding_window: false,
            hidden_act: candle_nn::Activation::Silu,
        }
    }

    /// Weights drawn at random for `config`, with those of its output layer
    /// left out when it shares its embeddings.
    fn weights(config: &Config) -> VarMap {
        let weights = VarMap::new();
        let builder = VarBuilder::from_varmap(&weights, DType::F32, &Device::Cpu);
        if config.tie_word_embeddings {
            candle_transformers::models::qwen2::Model::new(config, builder).unwrap();
        } else {
            let output = (config.vocab_size, config.hidden_size);
            let random = candle_nn::Init::Randn {
                mean: 0.0,
                stdev: 1.0,
            };
            // candle builds an output layer only when it finds its weights.
            builder
                .get_with_hints(output, "lm_head.weight", random)
                .unwrap();
            ModelForCausalLM::new(config, builder).unwrap();
        }
        weights
    }

    /// The same `weights`, read in `dtype`.
    fn read_in(weights: &VarMap, dtype: DType) -> VarBuilder<'static> {
        let tensors = weights
            .data()
            .lock()
            .unwrap()
            .iter()
            .map(|(name, var)| (name.clone(), var.as_tensor().to_dtype(dtype).unwrap()))
            .collect();
        VarBuilder::from_tensors(tensors, dtype, &Device::Cpu)
    }

    /// `count` tokens, all different from their neighbours.
    fn tokens(count: u32) -> Vec<u32> {
        (0..count).map(|place| place * 7 % 50).collect()
    }

    fn row(tokens: &[u32]) -> Tensor {
        Tensor::new(tokens, &Device::Cpu)
            .and_then(|tokens| tokens.unsqueeze(0))
            .unwrap()
    }

    fn values(scores: &Tensor) -> Vec<f32> {
        scores.to_dtype(DType::F32).unwrap().to_vec1().unwrap()
    }

    /// The largest difference between two lists of numbers, compared with
    /// the largest of them: the weights are drawn at random.
    fn gap(one: &[f32], other: &[f32]) -> f32 {
        assert_eq!(one.len(), other.len());
        let largest = |values: &mut dyn Iterator<Item = f32>| values.fold(0.0, f32::max);
        let difference = largest(&mut one.iter().zip(other).map(|(a, b)| (a - b).abs()));
        difference / largest(&mut other.iter().map(|value| value.abs()))
    }

    #[test]
    fn it_gives_the_scores_of_candle_s_own_network() {
        for tie_word_embeddings in [false, true] {
            let config = Config {
                tie_word_embeddings,
                ..config()
            };
            let weights = weights(&config);
            let mut ours = Qwen2::new(&config, read_in(&weights, DType::F32)).unwrap();
            let mut theirs = ModelForCausalLM::new(&config, read_in(&weights, DType::F32)).unwrap();
            let tokens = tokens(41);

            // A conversation, then one token after it, as a reply is written.
            for (read, position) in [(&tokens[..40], 0), (&tokens[40..], 40)] {
                let scores = ours.next_token_scores(&row(read), position).unwrap();
                let expected = theirs.forward(&row(read), position).unwrap();
                let expected = expected.flatten_all().unwrap();

                let gap = gap(&values(&scores), &values(&expected));
                assert!(gap < 1e-5, "{gap} apart at {position}");
            }
        }
    }

    #[test]
    fn a_conversation_read_in_blocks_gives_the_scores_of_one_read_at_once() {
        let config = config();
        let weights = weights(&config);
        for (dtype, tolerance) in [(DType::F32, 1e-5), (DType::F16, 1e-2)] {
            let mut network = Qwen2::new(&config, read_in(&weights, dtype)).unwrap();
            let tokens = tokens(50);
            let at_once = network.next_token_scores(&row(&tokens), 0).unwrap();
            network.forget();

            let mut in_blocks = None;
            for (block, position) in tokens.chunks(16).zip((0..).step_by(16)) {
                in_blocks = Some(network.next_token_scores(&row(block), position).unwrap());
            }

            let gap = gap(&values(&at_once), &values(&in_blocks.unwrap()));
            assert!(gap < tolerance, "{gap} apart in {dtype:?}");
        }
    }

    #[test]
    fn far_in_a_long_conversation_f16_still_tells_the_place_of_each_token() {
        // Past 16,384, F16 holds one whole number out of 16.
        let places = |dtype| {
            let places = Places::new(&config(), dtype, &Device::Cpu).unwrap();
            let far = places.of(20_001, 16).unwrap();
            [far.cos, far.sin].map(|angles| values(&angles.flatten_all().unwrap()))
        };

        let [cos, sin] = places(DType::F16);
        let [exact_cos, exact_sin] = places(DType::F32);

        let gap = gap(&cos, &exact_cos).max(gap(&sin, &exact_sin));
        assert!(gap < 1e-3, "{gap} apart");
    }
}
