//! What a network is made of, in words that suit every family: `families`
//! writes a plan from a model's `config.json`, and the decoder builds it.

use candle_nn::Activation;
use libria_domain::AttentionShape;

use crate::memory::{Attention, Sliding, count};
use crate::places::Turning;

/// The plan of a network.
#[derive(Debug, Clone)]
pub(crate) struct Plan {
    pub(crate) vocabulary: usize,
    /// How many numbers stand for a token between two layers.
    pub(crate) size: usize,
    pub(crate) activation: Activation,
    pub(crate) norms: Norms,
    pub(crate) embedding: Embedding,
    pub(crate) attention: AttentionPlan,
    /// The layers, in order.
    pub(crate) layers: Vec<LayerPlan>,
    /// The ways the layers are told the place of a token.
    pub(crate) places: Vec<Turning>,
    pub(crate) scoring: Scoring,
    /// The longest conversation the model was trained to read, in tokens.
    pub(crate) trained_context: usize,
}

impl Plan {
    /// What the network keeps of a conversation, for the memory it takes.
    pub(crate) fn attention_memory(&self) -> Attention {
        let shape = |layers| AttentionShape {
            layers,
            kept_heads: count(self.attention.kept_heads),
            head_size: count(self.attention.head_size),
        };
        let mut full = 0;
        let mut sliding = 0;
        let mut furthest = 0;
        let mut table_numbers: u64 = 0;
        for layer in &self.layers {
            match &layer.mixer {
                Mixer::Attention { window: None, .. } => full += 1,
                Mixer::Attention {
                    window: Some(window),
                    ..
                } => {
                    sliding += 1;
                    furthest = furthest.max(*window);
                }
                Mixer::Delta(delta) => {
                    let numbers = delta.value_heads * delta.key_size * delta.value_size;
                    table_numbers = table_numbers.saturating_add(count(numbers));
                }
            }
        }
        Attention {
            heads: count(self.attention.heads),
            kept: shape(full),
            sliding: (sliding > 0).then(|| Sliding {
                kept: shape(sliding),
                tokens: count(furthest),
            }),
            table_numbers,
        }
    }
}

/// Where the norms of a layer stand, and how they are stored.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Norms {
    pub(crate) place: NormPlace,
    pub(crate) eps: f64,
    /// The one of the norms that come after a part of a layer.
    pub(crate) eps_after: f64,
    /// Whether the files hold the weights of a layer's norms minus one.
    pub(crate) centred: bool,
    /// The same for the last norm, before the scores.
    pub(crate) last_centred: bool,
}

/// Where the norms of a layer stand.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum NormPlace {
    /// Before the attention and before the feed-forward layer.
    Before,
    /// After each of the two.
    After,
    /// Before and after each.
    Around,
}

/// What is done to the numbers that stand for a token before the first
/// layer.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Embedding {
    /// They are multiplied by this.
    Scaled(f64),
    /// They go through a norm without weights.
    Normed,
}

/// What every attention layer of a network has in common.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct AttentionPlan {
    pub(crate) heads: usize,
    /// How many heads have a key and a value of their own; the others share
    /// them.
    pub(crate) kept_heads: usize,
    pub(crate) head_size: usize,
    /// What the scores are multiplied by.
    pub(crate) scale: f64,
    /// The limit the scores are gently kept under.
    pub(crate) softcap: Option<f64>,
    /// Whether one matrix gives the queries, the keys and the values.
    pub(crate) fused: bool,
    pub(crate) norms: HeadNorms,
    pub(crate) gate: Gate,
}

/// What the queries and the keys go through before they are compared.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum HeadNorms {
    None,
    /// A norm on the numbers of each head; `centred` as for [`Norms`].
    PerHead {
        centred: bool,
    },
    /// A norm on the numbers of all the heads together.
    AllHeads,
    /// A norm without weights, then the queries multiplied by this.
    Unweighted {
        queries: f64,
    },
}

/// What decides how much of each head's answer goes through.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Gate {
    None,
    /// Numbers given with the queries.
    WithQueries,
    /// A matrix of its own.
    Own,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct LayerPlan {
    pub(crate) mixer: Mixer,
    pub(crate) feed_forward: FeedForwardPlan,
    /// What each part adds is multiplied by this.
    pub(crate) added: f64,
}

/// The part of a layer that looks at the other tokens.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Mixer {
    Attention {
        /// How many tokens it looks at, itself included: all when `None`.
        window: Option<usize>,
        /// Which of the plan's places it is told, if any.
        places: Option<usize>,
    },
    /// A memory of fixed size, whatever the length of the conversation.
    Delta(DeltaPlan),
}

/// The sizes of a gated delta network (Qwen3.5).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct DeltaPlan {
    pub(crate) key_heads: usize,
    pub(crate) value_heads: usize,
    pub(crate) key_size: usize,
    pub(crate) value_size: usize,
    /// How many tokens in a row are mixed before it reads them.
    pub(crate) taps: usize,
}

/// The part of a layer that works on each token alone.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum FeedForwardPlan {
    Dense {
        size: usize,
        /// Whether one matrix gives the gate and what it lets through.
        fused: bool,
    },
    Experts(ExpertsPlan),
}

/// Several feed-forward networks, of which each token goes through a few.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ExpertsPlan {
    pub(crate) experts: usize,
    /// How many experts each token goes through.
    pub(crate) chosen: usize,
    pub(crate) size: usize,
    /// Whether the shares of the experts chosen are made to add up to one.
    pub(crate) whole: bool,
    /// The size of the one every token goes through, if any.
    pub(crate) shared: Option<usize>,
    /// Whether the weights have the names Mixtral gave them.
    pub(crate) named_as_mixtral: bool,
}

/// What is done to the scores of the vocabulary.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Scoring {
    pub(crate) factor: f64,
    /// The limit they are gently kept under.
    pub(crate) softcap: Option<f64>,
}
