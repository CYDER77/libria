use std::collections::BTreeMap;

use candle_core::{D, DType, Result, Tensor};
use candle_nn::{Activation, Linear, VarBuilder};

use super::plan::{ExpertsPlan, FeedForwardPlan, Plan};
use super::{halves, linear, opened};

/// The part of a layer that works on each token alone.
#[derive(Debug)]
pub(super) enum FeedForward {
    Dense(Dense),
    Experts(Experts),
}

impl FeedForward {
    /// That of the layer whose `weights` these are.
    pub(super) fn new(plan: &Plan, part: &FeedForwardPlan, weights: &VarBuilder) -> Result<Self> {
        let of = |size, names: [&str; 3], weights: &VarBuilder| {
            Dense::new(plan.size, size, names, plan.activation, weights)
        };
        match part {
            FeedForwardPlan::Dense { size, fused: false } => {
                Ok(Self::Dense(of(*size, NAMES, &weights.pp("mlp"))?))
            }
            FeedForwardPlan::Dense { size, fused: true } => {
                let weights = weights.pp("mlp");
                Ok(Self::Dense(Dense {
                    gate_and_up: GateAndUp::Together(linear(
                        plan.size,
                        2 * size,
                        "gate_up_proj",
                        &weights,
                    )?),
                    down: linear(*size, plan.size, "down_proj", &weights)?,
                    activation: plan.activation,
                }))
            }
            FeedForwardPlan::Experts(experts) => {
                Ok(Self::Experts(Experts::new(plan, *experts, weights)?))
            }
        }
    }

    pub(super) fn forward(&self, read: &Tensor) -> Result<Tensor> {
        match self {
            Self::Dense(dense) => dense.forward(read),
            Self::Experts(experts) => experts.forward(read),
        }
    }
}

/// The gate, what it lets through, and the way back to the network's size.
const NAMES: [&str; 3] = ["gate_proj", "up_proj", "down_proj"];
const MIXTRAL_NAMES: [&str; 3] = ["w1", "w3", "w2"];

#[derive(Debug)]
pub(super) struct Dense {
    gate_and_up: GateAndUp,
    down: Linear,
    activation: Activation,
}

#[derive(Debug)]
enum GateAndUp {
    Apart { gate: Linear, up: Linear },
    Together(Linear),
}

impl Dense {
    fn new(
        size: usize,
        inner: usize,
        [gate, up, down]: [&str; 3],
        activation: Activation,
        weights: &VarBuilder,
    ) -> Result<Self> {
        Ok(Self {
            gate_and_up: GateAndUp::Apart {
                gate: linear(size, inner, gate, weights)?,
                up: linear(size, inner, up, weights)?,
            },
            down: linear(inner, size, down, weights)?,
            activation,
        })
    }

    fn forward(&self, read: &Tensor) -> Result<Tensor> {
        let (gate, up) = match &self.gate_and_up {
            GateAndUp::Apart { gate, up } => (read.apply(gate)?, read.apply(up)?),
            GateAndUp::Together(both) => halves(&read.apply(both)?)?,
        };
        (gate.apply(&self.activation)? * up)?.apply(&self.down)
    }
}

/// Several feed-forward networks, of which each token goes through the few
/// a router chooses for it.
#[derive(Debug)]
pub(super) struct Experts {
    plan: ExpertsPlan,
    router: Linear,
    experts: Vec<Dense>,
    shared: Option<(Dense, Linear)>,
}

impl Experts {
    fn new(plan: &Plan, experts: ExpertsPlan, weights: &VarBuilder) -> Result<Self> {
        let (part, names) = if experts.named_as_mixtral {
            ("block_sparse_moe", MIXTRAL_NAMES)
        } else {
            ("mlp", NAMES)
        };
        let weights = weights.pp(part);
        let of = |size, names, weights: &VarBuilder| {
            Dense::new(plan.size, size, names, plan.activation, weights)
        };
        let each = weights.pp("experts");
        Ok(Self {
            plan: experts,
            router: candle_nn::linear_no_bias(plan.size, experts.experts, weights.pp("gate"))?,
            experts: if each.contains_tensor("gate_up_proj") {
                together(plan, experts, &each)?
            } else {
                (0..experts.experts)
                    .map(|expert| of(experts.size, names, &each.pp(expert)))
                    .collect::<Result<_>>()?
            },
            shared: match experts.shared {
                None => None,
                Some(size) => Some((
                    of(size, NAMES, &weights.pp("shared_expert"))?,
                    candle_nn::linear_no_bias(plan.size, 1, weights.pp("shared_expert_gate"))?,
                )),
            },
        })
    }

    fn forward(&self, read: &Tensor) -> Result<Tensor> {
        let tokens = read.flatten_to(1)?;
        let mut worked = match &self.shared {
            None => tokens.zeros_like()?,
            Some((shared, gate)) => shared
                .forward(&tokens)?
                .broadcast_mul(&opened(&tokens.apply(gate)?)?)?,
        };
        let shares = candle_nn::ops::softmax(
            &tokens.apply(&self.router)?.to_dtype(DType::F32)?,
            D::Minus1,
        )?;
        for (expert, (rows, shares)) in self.chosen(&shares.to_vec2()?) {
            let count = rows.len();
            let rows = Tensor::from_vec(rows, count, read.device())?;
            let shares = Tensor::from_vec(shares, (count, 1), read.device())?;
            let part = expert
                .forward(&tokens.index_select(&rows, 0)?)?
                .broadcast_mul(&shares.to_dtype(read.dtype())?)?;
            worked = worked.index_add(&rows, &part, 0)?;
        }
        worked.reshape(read.shape())
    }

    /// The experts chosen by the `shares` of each token, each with the
    /// tokens that go through it and its share of their results.
    fn chosen(&self, shares: &[Vec<f32>]) -> impl Iterator<Item = (&Dense, (Vec<u32>, Vec<f32>))> {
        let mut chosen: BTreeMap<usize, (Vec<u32>, Vec<f32>)> = BTreeMap::new();
        for (token, shares) in (0..).zip(shares) {
            let mut ranked: Vec<(usize, f32)> = shares.iter().copied().enumerate().collect();
            ranked.sort_unstable_by(|(_, one), (_, other)| other.total_cmp(one));
            ranked.truncate(self.plan.chosen);
            let whole = if self.plan.whole {
                ranked.iter().map(|(_, share)| share).sum()
            } else {
                1.0
            };
            for (expert, share) in ranked {
                let (tokens, shares) = chosen.entry(expert).or_default();
                tokens.push(token);
                shares.push(share / whole);
            }
        }
        chosen
            .into_iter()
            .filter_map(|(expert, tokens)| Some((self.experts.get(expert)?, tokens)))
    }
}

/// The experts whose weights the files hold together, one after the other.
fn together(plan: &Plan, experts: ExpertsPlan, weights: &VarBuilder) -> Result<Vec<Dense>> {
    let ExpertsPlan { experts, size, .. } = experts;
    let gate_and_up = weights.get((experts, 2 * size, plan.size), "gate_up_proj")?;
    let down = weights.get((experts, plan.size, size), "down_proj")?;
    let of = |all: &Tensor, expert| all.narrow(0, expert, 1)?.squeeze(0);
    (0..experts)
        .map(|expert| {
            Ok(Dense {
                gate_and_up: GateAndUp::Together(Linear::new(of(&gate_and_up, expert)?, None)),
                down: Linear::new(of(&down, expert)?, None),
                activation: plan.activation,
            })
        })
        .collect()
}
