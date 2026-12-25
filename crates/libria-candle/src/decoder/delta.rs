use candle_core::{D, DType, Result, Tensor};
use candle_nn::{Activation, Linear, Module, RmsNorm, VarBuilder};

use super::linear;
use super::plan::{DeltaPlan, Plan};

/// How many tokens are worked out together. Their results are the same as
/// one by one; the work grows with the square of it, the number of steps
/// shrinks with it.
const CHUNK: usize = 64;

/// A gated delta network (Qwen3.5): in place of the keys and values of the
/// whole conversation, a table of fixed size, which each token corrects by
/// the difference ("delta") between what the table says of its key and its
/// own value, and which fades as the conversation goes.
///
/// After transformers' `torch_chunk_gated_delta_rule`. It counts in F32
/// whatever the type of the weights, as transformers does: the table is
/// corrected thousands of times.
#[derive(Debug)]
pub(super) struct Delta {
    plan: DeltaPlan,
    activation: Activation,
    given: Linear,
    gate: Linear,
    /// How much each token corrects the table.
    correction: Linear,
    /// How much the table fades at each token.
    fading: Linear,
    fading_bias: Tensor,
    fading_rate: Tensor,
    /// What mixes each number with those of the tokens just before.
    taps: Tensor,
    norm: RmsNorm,
    output: Linear,
    kept: Option<Kept>,
}

#[derive(Debug)]
struct Kept {
    /// The last tokens read, for the taps.
    given: Tensor,
    /// The table of each head: keys by values.
    table: Tensor,
}

impl Delta {
    pub(super) fn new(plan: &Plan, delta: DeltaPlan, weights: &VarBuilder) -> Result<Self> {
        let heads = delta.value_heads;
        let keys = delta.key_heads * delta.key_size;
        let values = heads * delta.value_size;
        let given = 2 * keys + values;
        let wide = |weight: Tensor| weight.to_dtype(DType::F32);
        let norm_weight = weights.get(delta.value_size, "norm.weight")?;
        Ok(Self {
            plan: delta,
            activation: plan.activation,
            given: linear(plan.size, given, "in_proj_qkv", weights)?,
            gate: linear(plan.size, values, "in_proj_z", weights)?,
            correction: linear(plan.size, heads, "in_proj_b", weights)?,
            fading: linear(plan.size, heads, "in_proj_a", weights)?,
            fading_bias: wide(weights.get(heads, "dt_bias")?)?,
            fading_rate: wide(weights.get(heads, "A_log")?)?.exp()?,
            taps: wide(weights.get((given, 1, delta.taps), "conv1d.weight")?)?
                .squeeze(1)?
                .t()?,
            norm: RmsNorm::new(wide(norm_weight)?, plan.norms.eps),
            output: linear(values, plan.size, "out_proj", weights)?,
            kept: None,
        })
    }

    /// Forgets the conversation.
    pub(super) fn forget(&mut self) {
        self.kept = None;
    }

    /// What the tokens `read`, one row of them, see in the table.
    pub(super) fn forward(&mut self, read: &Tensor) -> Result<Tensor> {
        let dtype = read.dtype();
        let read = read.squeeze(0)?;
        let count = read.dim(0)?;
        let wide = |layer: &Linear| read.apply(layer)?.to_dtype(DType::F32);
        let DeltaPlan {
            key_heads,
            value_heads,
            key_size,
            value_size,
            taps,
        } = self.plan;

        let given = wide(&self.given)?;
        let (table, before) = match self.kept.take() {
            Some(kept) => (kept.table, kept.given),
            None => (
                Tensor::zeros(
                    (value_heads, key_size, value_size),
                    DType::F32,
                    read.device(),
                )?,
                Tensor::zeros((taps - 1, given.dim(1)?), DType::F32, read.device())?,
            ),
        };
        let given = Tensor::cat(&[before, given], 0)?;
        let before = given.narrow(0, count, taps - 1)?.copy()?;
        let given = self.tapped(&given, count)?.apply(&self.activation)?;

        // By head: tokens, then the numbers of the head.
        let keys = key_heads * key_size;
        let by_head = |from: usize, heads: usize, size: usize| {
            given
                .narrow(1, from, heads * size)?
                .reshape((count, heads, 1, size))?
                // Heads of values may share a key.
                .broadcast_as((count, heads, value_heads / heads, size))?
                .reshape((count, value_heads, size))?
                .transpose(0, 1)?
                .contiguous()
        };
        let query = (unit(&by_head(0, key_heads, key_size)?)? * (key_size as f64).powf(-0.5))?;
        let key = unit(&by_head(keys, key_heads, key_size)?)?;
        let value = by_head(2 * keys, value_heads, value_size)?;
        let correction = candle_nn::ops::sigmoid(&wide(&self.correction)?)?;
        let fading = softplus(&wide(&self.fading)?.broadcast_add(&self.fading_bias)?)?
            .broadcast_mul(&self.fading_rate)?
            .neg()?;

        let tokens = Tokens {
            query,
            key,
            value,
            correction: correction.t()?.contiguous()?,
            fading: fading.t()?.contiguous()?,
        };
        let (seen, table) = tokens.correct(table)?;
        self.kept = Some(Kept {
            given: before,
            table,
        });

        let seen = seen.transpose(0, 1)?.contiguous()?;
        let gate = wide(&self.gate)?.reshape((count, value_heads, value_size))?;
        (self.norm.forward(&seen)? * gate.silu()?)?
            .reshape((count, value_heads * value_size))?
            .to_dtype(dtype)?
            .apply(&self.output)?
            .unsqueeze(0)
    }

    /// The last `count` tokens of `given`, each mixed with those before it.
    fn tapped(&self, given: &Tensor, count: usize) -> Result<Tensor> {
        let tap = |tap: usize| {
            given
                .narrow(0, tap, count)?
                .broadcast_mul(&self.taps.get(tap)?)
        };
        let mut mixed = tap(0)?;
        for place in 1..self.plan.taps {
            mixed = (mixed + tap(place)?)?;
        }
        Ok(mixed)
    }
}

/// What the tokens of a block bring to the table, by head, then by token.
struct Tokens {
    query: Tensor,
    key: Tensor,
    value: Tensor,
    /// The share of the difference each token corrects.
    correction: Tensor,
    /// The logarithm of what is left of the table at each token.
    fading: Tensor,
}

impl Tokens {
    /// What each token sees in `table`, once it and those before it have
    /// corrected it, and the table they leave.
    fn correct(&self, mut table: Tensor) -> Result<(Tensor, Tensor)> {
        let count = self.query.dim(1)?;
        let mut seen = Vec::new();
        for start in (0..count).step_by(CHUNK) {
            let length = CHUNK.min(count - start);
            let part = |all: &Tensor| all.narrow(1, start, length)?.contiguous();
            let chunk = Self {
                query: part(&self.query)?,
                key: part(&self.key)?,
                value: part(&self.value)?,
                correction: part(&self.correction)?,
                fading: part(&self.fading)?,
            };
            let (of_chunk, corrected) = chunk.correct_at_once(&table)?;
            seen.push(of_chunk);
            table = corrected;
        }
        Ok((Tensor::cat(&seen, 1)?, table))
    }

    /// The same for the tokens of one chunk, worked out together.
    ///
    /// Each token's correction depends on those of the tokens before it: a
    /// triangular system, solved for the part that comes from the tokens and
    /// for the part that comes from the table.
    fn correct_at_once(&self, table: &Tensor) -> Result<(Tensor, Tensor)> {
        let length = self.query.dim(1)?;
        let device = table.device();
        // What is left of the table since the start of the chunk.
        let left = self.fading.cumsum(1)?;
        let remaining = left.exp()?.unsqueeze(2)?;
        // And from each token to each later one; nothing to earlier ones.
        let between = left
            .unsqueeze(2)?
            .broadcast_sub(&left.unsqueeze(1)?)?
            .minimum(0.0)?
            .exp()?
            .broadcast_mul(&Tensor::tril2(length, DType::F32, device)?)?;
        let correction = self.correction.unsqueeze(2)?;
        let corrected_key = self.key.broadcast_mul(&correction)?;
        let keys = self.key.transpose(1, 2)?.contiguous()?;
        let value_size = self.value.dim(D::Minus1)?;
        let solved = solve(
            &(corrected_key.matmul(&keys)? * &between)?,
            &Tensor::cat(
                &[
                    self.value.broadcast_mul(&correction)?,
                    corrected_key.broadcast_mul(&remaining)?,
                ],
                2,
            )?,
        )?;
        let from_tokens = solved.narrow(2, 0, value_size)?;
        let from_table = solved
            .narrow(2, value_size, self.key.dim(D::Minus1)?)?
            .contiguous()?
            .matmul(table)?;
        let written = (from_tokens - from_table)?;

        let seen = (self.query.broadcast_mul(&remaining)?.matmul(table)?
            + (self.query.matmul(&keys)? * &between)?.matmul(&written)?)?;
        let last = left.narrow(1, length - 1, 1)?;
        let to_the_end = last.broadcast_sub(&left)?.exp()?.unsqueeze(2)?;
        let table = (table.broadcast_mul(&last.exp()?.unsqueeze(2)?)?
            + self
                .key
                .broadcast_mul(&to_the_end)?
                .transpose(1, 2)?
                .contiguous()?
                .matmul(&written)?)?;
        Ok((seen, table))
    }
}

/// Solves `system` times the answer = `given` for each head, `system` being
/// lower triangular with ones on its diagonal, whatever it holds there.
fn solve(system: &Tensor, given: &Tensor) -> Result<Tensor> {
    let (heads, length, width) = given.dims3()?;
    let system: Vec<f32> = system.flatten_all()?.to_vec1()?;
    let mut solved: Vec<f32> = given.flatten_all()?.to_vec1()?;
    if length > 1 {
        let systems = system.chunks_exact(length * length);
        for (system, solved) in systems.zip(solved.chunks_exact_mut(length * width)) {
            for (place, factors) in system.chunks_exact(length).enumerate() {
                let (before, from) = solved.split_at_mut(place * width);
                let (row, _) = from.split_at_mut(width);
                for (factor, earlier) in factors.iter().zip(before.chunks_exact(width)) {
                    for (number, earlier) in row.iter_mut().zip(earlier) {
                        *number -= factor * earlier;
                    }
                }
            }
        }
    }
    Tensor::from_vec(solved, (heads, length, width), given.device())
}

/// `vectors`, each made one long.
fn unit(vectors: &Tensor) -> Result<Tensor> {
    let length = (vectors.sqr()?.sum_keepdim(D::Minus1)? + 1e-6)?.sqrt()?;
    vectors.broadcast_div(&length)
}

/// The logarithm of one plus the exponential of `numbers`, which a large
/// number does not overflow.
fn softplus(numbers: &Tensor) -> Result<Tensor> {
    numbers.relu()? + (numbers.abs()?.neg()?.exp()? + 1.0)?.log()?
}

#[cfg(test)]
mod tests {
    use candle_core::Device;

    use super::*;

    #[test]
    fn a_triangular_system_is_solved_for_each_head() {
        let tensor = |values: Vec<f32>, shape: (usize, usize, usize)| {
            Tensor::from_vec(values, shape, &Device::Cpu).unwrap()
        };
        // The ones of the diagonal are not read.
        let system = tensor(
            vec![
                9.0, 0.0, 0.0, 2.0, 9.0, 0.0, 1.0, 3.0, 9.0, //
                9.0, 0.0, 0.0, 0.0, 9.0, 0.0, 0.0, 0.0, 9.0,
            ],
            (2, 3, 3),
        );
        let given = tensor(vec![1.0, 5.0, 20.0, 7.0, 8.0, 9.0], (2, 3, 1));

        let solved = solve(&system, &given).unwrap();

        assert_eq!(
            solved.flatten_all().unwrap().to_vec1::<f32>().unwrap(),
            [1.0, 3.0, 10.0, 7.0, 8.0, 9.0]
        );
    }

    #[test]
    fn a_large_number_does_not_overflow_softplus() {
        let numbers = Tensor::new(&[-200.0_f32, 0.0, 200.0], &Device::Cpu).unwrap();

        let softplus: Vec<f32> = softplus(&numbers).unwrap().to_vec1().unwrap();

        assert_eq!(softplus[0], 0.0);
        assert!((softplus[1] - 2.0_f32.ln()).abs() < 1e-6);
        assert_eq!(softplus[2], 200.0);
    }
}
