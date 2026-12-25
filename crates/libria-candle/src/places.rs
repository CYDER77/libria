//! Where each token stands in the conversation, as the angles by which its
//! keys and queries are turned (rotary position embeddings).

use std::f64::consts::PI;

use candle_core::{D, DType, Device, Result, Tensor};

/// How a family tells its network the place of a token.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Turning {
    /// How much slower each pair of numbers turns than the one before.
    pub(crate) theta: f64,
    /// How many of a head's numbers turn: all, or the first ones.
    pub(crate) size: usize,
    pub(crate) stretch: Stretch,
    /// By how much the queries grow each time the conversation gets longer
    /// by so many tokens (Ministral 3).
    pub(crate) query_growth: Option<(f64, usize)>,
}

/// How the places a model was first trained with are stretched, for it to
/// read longer conversations.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Stretch {
    None,
    /// Every place `factor` times closer to the first.
    Linear {
        factor: f64,
    },
    /// The slow pairs slowed down `factor` times, the fast ones kept, those
    /// in between in proportion (Llama 3.1).
    Llama3 {
        factor: f64,
        low: f64,
        high: f64,
        original: usize,
    },
    /// The same idea, with other bounds, and scores made `strength` times
    /// stronger (YaRN).
    Yarn {
        factor: f64,
        fast: f64,
        slow: f64,
        original: usize,
        strength: f64,
    },
    LongRope(LongRope),
}

/// A factor of its own for each pair: one list for the conversations the
/// model was first trained on, one for the longer ones (Phi-3).
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct LongRope {
    pub(crate) short: Vec<f64>,
    pub(crate) long: Vec<f64>,
    /// The longest conversation for the first list.
    pub(crate) original: usize,
    pub(crate) strength: f64,
}

impl Turning {
    /// The angle by which each pair of numbers turns from one token to the
    /// next, in a context window of `window` tokens.
    ///
    /// Phi-3 has two lists of them. transformers changes from one to the
    /// other when a conversation gets long; the window decides here, as in
    /// llama.cpp: a conversation then keeps the same places as it grows.
    fn speeds(&self, window: usize) -> Vec<f64> {
        let size = self.size as f64;
        let usual = (0..self.size)
            .step_by(2)
            .map(|place| self.theta.powf(-(place as f64) / size));
        match &self.stretch {
            Stretch::None => usual.collect(),
            Stretch::Linear { factor } => usual.map(|speed| speed / factor).collect(),
            Stretch::Llama3 {
                factor,
                low,
                high,
                original,
            } => {
                let original = *original as f64;
                usual
                    .map(|speed| {
                        // How many times the pair turns whole over the
                        // conversations of the first training.
                        let turns = original * speed / (2.0 * PI);
                        let kept = ((turns - low) / (high - low)).clamp(0.0, 1.0);
                        kept * speed + (1.0 - kept) * speed / factor
                    })
                    .collect()
            }
            Stretch::Yarn {
                factor,
                fast,
                slow,
                original,
                ..
            } => {
                let pair_turning = |turns: f64| {
                    size * (*original as f64 / (turns * 2.0 * PI)).ln() / (2.0 * self.theta.ln())
                };
                let first = pair_turning(*fast).floor().max(0.0);
                let last = pair_turning(*slow).ceil().min(size - 1.0);
                // Not zero, which nothing can be divided by.
                let between = (last - first).max(0.001);
                usual
                    .enumerate()
                    .map(|(pair, speed)| {
                        let slowed = ((pair as f64 - first) / between).clamp(0.0, 1.0);
                        slowed * speed / factor + (1.0 - slowed) * speed
                    })
                    .collect()
            }
            Stretch::LongRope(LongRope {
                short,
                long,
                original,
                ..
            }) => {
                let factors = if window > *original { long } else { short };
                usual
                    .zip(factors)
                    .map(|(speed, factor)| speed / factor)
                    .collect()
            }
        }
    }

    /// How much stronger the turned numbers are made.
    fn strength(&self) -> f64 {
        match &self.stretch {
            Stretch::Yarn { strength, .. } | Stretch::LongRope(LongRope { strength, .. }) => {
                *strength
            }
            Stretch::None | Stretch::Linear { .. } | Stretch::Llama3 { .. } => 1.0,
        }
    }
}

/// The places of the tokens of a context window.
#[derive(Debug)]
pub(crate) struct Places {
    cos: Tensor,
    sin: Tensor,
    /// How many of a head's numbers turn.
    size: usize,
    /// What the queries of each token are multiplied by.
    query_growth: Option<Tensor>,
}

impl Places {
    /// Those of a window of `window` tokens, in the type of the weights.
    pub(crate) fn new(
        turning: &Turning,
        window: usize,
        dtype: DType,
        device: &Device,
    ) -> Result<Self> {
        let speeds: Vec<f32> = turning
            .speeds(window)
            .iter()
            .map(|&speed| speed as f32)
            .collect();
        let size = 2 * speeds.len();
        let speeds = Tensor::new(speeds, device)?.unsqueeze(0)?;
        let places = Tensor::from_iter((0..window).map(|place| place as f32), device)?;
        // In F32, and only then in the type of the weights: F16 holds whole
        // numbers up to 2,048 only, and further on neighbours would get the
        // same place.
        let angles = places.unsqueeze(1)?.matmul(&speeds)?;
        let strength = turning.strength();
        let query_growth = match turning.query_growth {
            None => None,
            Some((growth, length)) => {
                let grown = |place| 1.0 + growth * (1.0 + (place / length.max(1)) as f64).ln();
                let grown =
                    Tensor::from_iter((0..window).map(|place| grown(place) as f32), device)?;
                Some(grown.unsqueeze(1)?.to_dtype(dtype)?)
            }
        };
        Ok(Self {
            cos: (angles.cos()? * strength)?.to_dtype(dtype)?,
            sin: (angles.sin()? * strength)?.to_dtype(dtype)?,
            size,
            query_growth,
        })
    }

    /// Those of `count` tokens from `position`.
    pub(crate) fn of(&self, position: usize, count: usize) -> Result<Self> {
        let part = |table: &Tensor| table.narrow(0, position, count);
        Ok(Self {
            cos: part(&self.cos)?,
            sin: part(&self.sin)?,
            size: self.size,
            query_growth: self.query_growth.as_ref().map(part).transpose()?,
        })
    }

    /// Turns the `keys` of these tokens: rows, heads, tokens, then the
    /// numbers of a head.
    pub(crate) fn turn(&self, keys: &Tensor) -> Result<Tensor> {
        let head_size = keys.dim(D::Minus1)?;
        if self.size == head_size {
            return candle_nn::rotary_emb::rope(&keys.contiguous()?, &self.cos, &self.sin);
        }
        let turned = keys.narrow(D::Minus1, 0, self.size)?.contiguous()?;
        let turned = candle_nn::rotary_emb::rope(&turned, &self.cos, &self.sin)?;
        let still = keys.narrow(D::Minus1, self.size, head_size - self.size)?;
        Tensor::cat(&[turned, still], D::Minus1)
    }

    /// The same for their `queries`, which may also grow.
    pub(crate) fn turn_queries(&self, queries: &Tensor) -> Result<Tensor> {
        let turned = self.turn(queries)?;
        match &self.query_growth {
            None => Ok(turned),
            Some(growth) => turned.broadcast_mul(growth),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn turning(stretch: Stretch) -> Turning {
        Turning {
            theta: 1_000_000.0,
            size: 8,
            stretch,
            query_growth: None,
        }
    }

    fn values(table: &Tensor) -> Vec<f32> {
        table
            .to_dtype(DType::F32)
            .and_then(|table| table.flatten_all()?.to_vec1())
            .unwrap()
    }

    #[test]
    fn far_in_a_long_conversation_f16_still_tells_the_place_of_each_token() {
        // Past 16,384, F16 holds one whole number out of 16.
        let places = |dtype| {
            let places = Places::new(&turning(Stretch::None), 32_768, dtype, &Device::Cpu);
            let far = places.unwrap().of(20_001, 16).unwrap();
            [far.cos, far.sin].map(|angles| values(&angles))
        };

        let [cos, sin] = places(DType::F16);
        let [exact_cos, exact_sin] = places(DType::F32);

        let near = |one: &[f32], other: &[f32]| {
            one.iter()
                .zip(other)
                .all(|(one, other)| (one - other).abs() < 1e-3)
        };
        assert!(near(&cos, &exact_cos) && near(&sin, &exact_sin));
    }

    #[test]
    fn the_window_decides_between_the_short_and_the_long_places() {
        let turning = turning(Stretch::LongRope(LongRope {
            short: vec![1.0; 4],
            long: vec![2.0; 4],
            original: 4_096,
            strength: 1.0,
        }));

        assert_eq!(turning.speeds(4_096)[0], 1.0);
        assert_eq!(turning.speeds(16_384)[0], 0.5);
    }
}
