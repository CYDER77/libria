use candle_core::{D, Result, Tensor};
use candle_nn::{Linear, Module, RmsNorm, VarBuilder};
use candle_transformers::utils::repeat_kv;

use super::plan::{AttentionPlan, Gate, HeadNorms, Plan};
use super::{HiddenAhead, halves, last, linear, norm, norm_without_weights, opened, softcapped};
use crate::places::Places;

/// The part of a layer where each token looks at those before it.
#[derive(Debug)]
pub(super) struct Attention {
    plan: AttentionPlan,
    window: Option<usize>,
    places: Option<usize>,
    given: Given,
    output: Linear,
    query_norm: Option<RmsNorm>,
    key_norm: Option<RmsNorm>,
    gate: Option<Linear>,
    /// The keys and the values of the conversation read so far: the last
    /// ones only, for a layer that looks no further.
    kept: Option<(Tensor, Tensor)>,
}

/// What gives the queries, the keys and the values.
#[derive(Debug)]
enum Given {
    Apart {
        query: Linear,
        key: Linear,
        value: Linear,
    },
    Together(Linear),
}

impl Attention {
    pub(super) fn new(
        plan: &Plan,
        window: Option<usize>,
        places: Option<usize>,
        weights: &VarBuilder,
    ) -> Result<Self> {
        let size = plan.size;
        let eps = plan.norms.eps;
        let attention = &plan.attention;
        let head_size = attention.head_size;
        let all = attention.heads * head_size;
        let shared = attention.kept_heads * head_size;
        let given = if attention.fused {
            Given::Together(linear(size, all + 2 * shared, "qkv_proj", weights)?)
        } else {
            let gates = match attention.gate {
                Gate::WithQueries => all,
                Gate::None | Gate::Own => 0,
            };
            Given::Apart {
                query: linear(size, all + gates, "q_proj", weights)?,
                key: linear(size, shared, "k_proj", weights)?,
                value: linear(size, shared, "v_proj", weights)?,
            }
        };
        let named = |of_queries, of_keys, centred| {
            let query_norm = norm(of_queries, eps, centred, &weights.pp("q_norm"))?;
            let key_norm = norm(of_keys, eps, centred, &weights.pp("k_norm"))?;
            Ok::<_, candle_core::Error>((Some(query_norm), Some(key_norm)))
        };
        let (query_norm, key_norm) = match attention.norms {
            HeadNorms::None => (None, None),
            HeadNorms::PerHead { centred } => named(head_size, head_size, centred)?,
            HeadNorms::AllHeads => named(all, shared, false)?,
            HeadNorms::Unweighted { .. } => {
                let norm = norm_without_weights(head_size, eps, weights.dtype(), weights.device())?;
                (Some(norm.clone()), Some(norm))
            }
        };
        Ok(Self {
            window,
            places,
            given,
            output: linear(all, size, "o_proj", weights)?,
            query_norm,
            key_norm,
            gate: match attention.gate {
                Gate::Own => Some(linear(size, all, "gate_proj", weights)?),
                Gate::None | Gate::WithQueries => None,
            },
            kept: None,
            plan: attention.clone(),
        })
    }

    /// Forgets the conversation.
    pub(super) fn forget(&mut self) {
        self.kept = None;
    }

    pub(super) fn forward(
        &mut self,
        read: &Tensor,
        places: &[Places],
        hidden: &mut HiddenAhead,
    ) -> Result<Tensor> {
        let (rows, count, _) = read.dims3()?;
        let (query, key, value, gate) = self.given(read)?;
        let query = self.by_head(query, self.plan.heads, self.query_norm.as_ref())?;
        let key = self.by_head(key, self.plan.kept_heads, self.key_norm.as_ref())?;
        let value = self.by_head(value, self.plan.kept_heads, None)?;
        let query = match self.plan.norms {
            HeadNorms::Unweighted { queries } => (query * queries)?,
            _ => query,
        };
        let (query, key) = match self.places.and_then(|which| places.get(which)) {
            Some(places) => (places.turn_queries(&query)?, places.turn(&key)?),
            None => (query.contiguous()?, key),
        };
        let (keys, values) = self.with_kept(key, value)?;

        let before = keys.dim(2)?.saturating_sub(count);
        let hidden = hidden.from(before, self.window)?;
        let sharing = self.plan.heads / self.plan.kept_heads;
        let keys = repeat_kv(keys, sharing)?.contiguous()?;
        let values = repeat_kv(values, sharing)?.contiguous()?;
        let scores = (query.matmul(&keys.transpose(2, 3)?)? * self.plan.scale)?;
        let scores = softcapped(scores, self.plan.softcap)?;
        let scores = match hidden {
            None => scores,
            Some(hidden) => scores.broadcast_add(&hidden)?,
        };
        let seen = candle_nn::ops::softmax_last_dim(&scores)?
            .matmul(&values)?
            .transpose(1, 2)?
            .reshape((rows, count, ()))?;
        let seen = match gate {
            None => seen,
            Some(gate) => (seen * opened(&gate)?)?,
        };
        seen.apply(&self.output)
    }

    /// The queries, the keys and the values of the tokens `read`, with the
    /// gate of what they will see, if any.
    fn given(&self, read: &Tensor) -> Result<(Tensor, Tensor, Tensor, Option<Tensor>)> {
        let (rows, count, _) = read.dims3()?;
        let AttentionPlan {
            heads,
            kept_heads,
            head_size,
            ..
        } = self.plan;
        let (query, key, value) = match &self.given {
            Given::Apart { query, key, value } => {
                (read.apply(query)?, read.apply(key)?, read.apply(value)?)
            }
            Given::Together(all) => {
                let given = read.apply(all)?;
                let (all, shared) = (heads * head_size, kept_heads * head_size);
                (
                    given.narrow(D::Minus1, 0, all)?,
                    given.narrow(D::Minus1, all, shared)?,
                    given.narrow(D::Minus1, all + shared, shared)?,
                )
            }
        };
        match self.plan.gate {
            Gate::None => Ok((query, key, value, None)),
            Gate::Own => {
                let gate = self
                    .gate
                    .as_ref()
                    .map(|gate| read.apply(gate))
                    .transpose()?;
                Ok((query, key, value, gate))
            }
            Gate::WithQueries => {
                // Each head has its queries, then its gate.
                let (query, gate) = halves(&query.reshape((rows, count, heads, ()))?)?;
                let flat = |part: Tensor| part.contiguous()?.reshape((rows, count, ()));
                Ok((flat(query)?, key, value, Some(flat(gate)?)))
            }
        }
    }

    /// `numbers` split between the `heads`, after their `norm`.
    fn by_head(&self, numbers: Tensor, heads: usize, norm: Option<&RmsNorm>) -> Result<Tensor> {
        let (rows, count, _) = numbers.dims3()?;
        let shape = (rows, count, heads, self.plan.head_size);
        let split = match (norm, self.plan.norms) {
            (None, _) => numbers.reshape(shape)?,
            (Some(norm), HeadNorms::AllHeads) => norm.forward(&numbers)?.reshape(shape)?,
            (Some(norm), _) => norm.forward(&numbers.reshape(shape)?)?,
        };
        split.transpose(1, 2)
    }

    /// The keys and the values of all the tokens a layer looks at: those of
    /// the block after those kept, which they join.
    fn with_kept(&mut self, key: Tensor, value: Tensor) -> Result<(Tensor, Tensor)> {
        let count = key.dim(2)?;
        let joined = |kept: &Tensor, new: &Tensor| match self.window {
            None => Tensor::cat(&[kept, new], 2),
            // The first token of the block looks at those just before it.
            Some(window) => Tensor::cat(&[&last(kept, 2, window.saturating_sub(1))?, new], 2),
        };
        let (keys, values) = match &self.kept {
            None => (key.contiguous()?, value.contiguous()?),
            Some((keys, values)) => (joined(keys, &key)?, joined(values, &value)?),
        };
        debug_assert!(keys.dim(2)? >= count);
        self.kept = Some((keys.clone(), values.clone()));
        Ok((keys, values))
    }
}
