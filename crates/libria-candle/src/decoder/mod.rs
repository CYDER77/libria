//! The network of every family this engine runs: a pile of layers, each of
//! which looks at the other tokens, then works on each token alone. The
//! families differ in a few choices, which a [`Plan`] holds.
//!
//! One network of our own rather than candle-transformers' one per family,
//! because those of candle-transformers 0.11.1 go wrong in the long
//! conversations LibrIA opens (ADR 0001): most place the tokens in the type
//! of the weights, where F16 confuses neighbours past 2,048; others fail on
//! the second block of a conversation, or leave out how a model's places
//! are stretched. The tests compare it with transformers for every family.

mod attention;
mod delta;
mod feed_forward;
pub(crate) mod plan;

use candle_core::{D, DType, Device, Result, Tensor};
use candle_nn::{Linear, Module, RmsNorm, VarBuilder};

use self::attention::Attention;
use self::delta::Delta;
use self::feed_forward::FeedForward;
use self::plan::{Embedding, LayerPlan, Mixer, NormPlace, Norms, Plan, Scoring};
use crate::network::Network;
use crate::places::Places;

/// The network of a [`Plan`], with what it keeps of the conversation it has
/// read.
#[derive(Debug)]
pub(crate) struct Decoder {
    embeddings: candle_nn::Embedding,
    embedding: Embedding,
    embedding_norm: Option<RmsNorm>,
    places: Vec<Places>,
    layers: Vec<Layer>,
    norm: RmsNorm,
    output: Linear,
    scoring: Scoring,
}

impl Decoder {
    /// The network of `plan`, with these `weights`, for conversations of
    /// `window` tokens at most.
    pub(crate) fn new(plan: &Plan, weights: &VarBuilder, window: usize) -> Result<Self> {
        let (dtype, device) = (weights.dtype(), weights.device());
        let network = weights.pp(network_prefix(|name| weights.contains_tensor(name)));
        let embeddings =
            candle_nn::embedding(plan.vocabulary, plan.size, network.pp("embed_tokens"))?;
        let layers = plan
            .layers
            .iter()
            .enumerate()
            .map(|(place, layer)| Layer::new(plan, layer, &network.pp("layers").pp(place)))
            .collect::<Result<_>>()?;
        let output = OUTPUTS
            .iter()
            .find(|name| weights.pp(name).contains_tensor("weight"));
        // A model without an output layer scores with its embeddings.
        let output = match output {
            Some(name) => candle_nn::linear_no_bias(plan.size, plan.vocabulary, weights.pp(name))?,
            None => Linear::new(embeddings.embeddings().clone(), None),
        };
        let Norms {
            eps, last_centred, ..
        } = plan.norms;
        Ok(Self {
            embeddings,
            embedding: plan.embedding,
            embedding_norm: match plan.embedding {
                Embedding::Normed => Some(norm_without_weights(plan.size, eps, dtype, device)?),
                Embedding::Scaled(_) => None,
            },
            places: plan
                .places
                .iter()
                .map(|turning| Places::new(turning, window, dtype, device))
                .collect::<Result<_>>()?,
            layers,
            norm: norm(plan.size, eps, last_centred, &network.pp("norm"))?,
            output,
            scoring: plan.scoring,
        })
    }
}

impl Network for Decoder {
    fn next_token_scores(&mut self, tokens: &Tensor, position: usize) -> Result<Tensor> {
        let count = tokens.dim(1)?;
        let read = self.embeddings.forward(tokens)?;
        let mut read = match (&self.embedding_norm, self.embedding) {
            (Some(norm), _) => norm.forward(&read)?,
            (None, Embedding::Scaled(factor)) if factor != 1.0 => (read * factor)?,
            (None, _) => read,
        };
        let places: Vec<Places> = self
            .places
            .iter()
            .map(|places| places.of(position, count))
            .collect::<Result<_>>()?;
        let mut hidden = HiddenAhead::new(count, read.dtype(), read.device());
        for layer in &mut self.layers {
            read = layer.forward(&read, &places, &mut hidden)?;
        }
        let scores = read
            .narrow(1, count.saturating_sub(1), 1)?
            .contiguous()?
            .apply(&self.norm)?
            .apply(&self.output)?
            .flatten_all()?;
        let scores = match self.scoring.factor {
            1.0 => scores,
            factor => (scores * factor)?,
        };
        softcapped(scores, self.scoring.softcap)
    }

    fn forget(&mut self) {
        for layer in &mut self.layers {
            match &mut layer.mixer {
                LayerMixer::Attention(attention) => attention.forget(),
                LayerMixer::Delta(delta) => delta.forget(),
            }
        }
    }
}

/// Where the weights of the network that writes text are: at the root, or
/// beside those that read images. `is_there` tells whether a weight is in
/// the files.
pub(crate) fn network_prefix(is_there: impl Fn(&str) -> bool) -> &'static str {
    ["model.language_model", "language_model.model"]
        .into_iter()
        .find(|prefix| is_there(&format!("{prefix}.embed_tokens.weight")))
        .unwrap_or("model")
}

/// The names of the output layer, by where the network is.
pub(crate) const OUTPUTS: [&str; 2] = ["lm_head", "language_model.lm_head"];

#[derive(Debug)]
struct Layer {
    before_mixer: Option<RmsNorm>,
    mixer: LayerMixer,
    after_mixer: Option<RmsNorm>,
    before_feed_forward: Option<RmsNorm>,
    feed_forward: FeedForward,
    after_feed_forward: Option<RmsNorm>,
    added: f64,
}

#[derive(Debug)]
enum LayerMixer {
    Attention(Attention),
    Delta(Delta),
}

impl Layer {
    fn new(plan: &Plan, layer: &LayerPlan, weights: &VarBuilder) -> Result<Self> {
        let Norms {
            place,
            eps,
            eps_after,
            centred,
            ..
        } = plan.norms;
        let norm = |name: Option<&str>, eps| {
            name.map(|name| norm(plan.size, eps, centred, &weights.pp(name)))
                .transpose()
        };
        // The names tell where the norms stood in the first networks.
        let (before_mixer, after_mixer, before_feed_forward, after_feed_forward) = match place {
            NormPlace::Before => (
                Some("input_layernorm"),
                None,
                Some("post_attention_layernorm"),
                None,
            ),
            NormPlace::After => (
                None,
                Some("post_attention_layernorm"),
                None,
                Some("post_feedforward_layernorm"),
            ),
            NormPlace::Around => (
                Some("input_layernorm"),
                Some("post_attention_layernorm"),
                Some("pre_feedforward_layernorm"),
                Some("post_feedforward_layernorm"),
            ),
        };
        Ok(Self {
            before_mixer: norm(before_mixer, eps)?,
            mixer: match &layer.mixer {
                Mixer::Attention { window, places } => {
                    let weights = weights.pp("self_attn");
                    LayerMixer::Attention(Attention::new(plan, *window, *places, &weights)?)
                }
                Mixer::Delta(delta) => {
                    LayerMixer::Delta(Delta::new(plan, *delta, &weights.pp("linear_attn"))?)
                }
            },
            after_mixer: norm(after_mixer, eps_after)?,
            before_feed_forward: norm(before_feed_forward, eps)?,
            feed_forward: FeedForward::new(plan, &layer.feed_forward, weights)?,
            after_feed_forward: norm(after_feed_forward, eps_after)?,
            added: layer.added,
        })
    }

    fn forward(
        &mut self,
        read: &Tensor,
        places: &[Places],
        hidden: &mut HiddenAhead,
    ) -> Result<Tensor> {
        let seen = normed(read.clone(), self.before_mixer.as_ref())?;
        let seen = match &mut self.mixer {
            LayerMixer::Attention(attention) => attention.forward(&seen, places, hidden)?,
            LayerMixer::Delta(delta) => delta.forward(&seen)?,
        };
        let read = self.add(read, normed(seen, self.after_mixer.as_ref())?)?;
        let worked = normed(read.clone(), self.before_feed_forward.as_ref())?;
        let worked = self.feed_forward.forward(&worked)?;
        self.add(&read, normed(worked, self.after_feed_forward.as_ref())?)
    }

    fn add(&self, read: &Tensor, part: Tensor) -> Result<Tensor> {
        if self.added == 1.0 {
            read + part
        } else {
            read + (part * self.added)?
        }
    }
}

fn normed(read: Tensor, norm: Option<&RmsNorm>) -> Result<Tensor> {
    match norm {
        None => Ok(read),
        Some(norm) => norm.forward(&read),
    }
}

/// A norm over `size` numbers; `centred` when the files hold its weights
/// minus one.
fn norm(size: usize, eps: f64, centred: bool, weights: &VarBuilder) -> Result<RmsNorm> {
    let weight = weights.get(size, "weight")?;
    let weight = if centred { (weight + 1.0)? } else { weight };
    Ok(RmsNorm::new(weight, eps))
}

fn norm_without_weights(size: usize, eps: f64, dtype: DType, device: &Device) -> Result<RmsNorm> {
    Ok(RmsNorm::new(Tensor::ones(size, dtype, device)?, eps))
}

/// The layer `name`, which adds a bias when the files hold one.
fn linear(input: usize, output: usize, name: &str, weights: &VarBuilder) -> Result<Linear> {
    let weights = weights.pp(name);
    candle_nn::linear_b(input, output, weights.contains_tensor("bias"), weights)
}

/// `scores`, gently kept under `limit` when there is one.
fn softcapped(scores: Tensor, limit: Option<f64>) -> Result<Tensor> {
    match limit {
        None => Ok(scores),
        Some(limit) => (scores / limit)?.tanh()? * limit,
    }
}

/// What hides from each token of a block those that come after it, and those
/// too far before it, for the layers that look only so far back. Made once
/// for all the layers that hide the same.
#[derive(Debug)]
struct HiddenAhead {
    /// The tokens of the block.
    count: usize,
    dtype: DType,
    device: Device,
    /// By how many tokens were read earlier, and how far a layer looks.
    made: Vec<((usize, Option<usize>), Tensor)>,
}

impl HiddenAhead {
    fn new(count: usize, dtype: DType, device: &Device) -> Self {
        Self {
            count,
            dtype,
            device: device.clone(),
            made: Vec::new(),
        }
    }

    /// Added to the scores each token of the block gives to the `before`
    /// tokens a layer kept, then to those of the block: minus infinity for
    /// those hidden from it. `None` when nothing is.
    fn from(&mut self, before: usize, window: Option<usize>) -> Result<Option<Tensor>> {
        let all = before + self.count;
        if self.count <= 1 && window.is_none_or(|window| all <= window) {
            return Ok(None);
        }
        let key = (before, window);
        if let Some((_, hidden)) = self.made.iter().find(|(made, _)| *made == key) {
            return Ok(Some(hidden.clone()));
        }
        let hidden: Vec<f32> = (before..all)
            .flat_map(|reader| {
                (0..all).map(move |read| {
                    let seen = read <= reader && window.is_none_or(|window| reader - read < window);
                    if seen { 0.0 } else { f32::NEG_INFINITY }
                })
            })
            .collect();
        let hidden =
            Tensor::from_vec(hidden, (self.count, all), &self.device)?.to_dtype(self.dtype)?;
        self.made.push((key, hidden.clone()));
        Ok(Some(hidden))
    }
}

/// The last `count` numbers of `table` along `dim`: all when it has fewer.
fn last(table: &Tensor, dim: usize, count: usize) -> Result<Tensor> {
    let all = table.dim(dim)?;
    table.narrow(dim, all.saturating_sub(count), all.min(count))
}

/// The sigmoid of `numbers`, between 0 and 1, by which a gate multiplies.
fn opened(numbers: &Tensor) -> Result<Tensor> {
    candle_nn::ops::sigmoid(numbers)
}

/// The size of the last dimension, split in two.
fn halves(numbers: &Tensor) -> Result<(Tensor, Tensor)> {
    let half = numbers.dim(D::Minus1)? / 2;
    Ok((
        numbers.narrow(D::Minus1, 0, half)?,
        numbers.narrow(D::Minus1, half, half)?,
    ))
}
