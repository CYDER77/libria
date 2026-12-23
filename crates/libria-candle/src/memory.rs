use libria_application::ports::InferenceError;
use libria_domain::{MemoryShortage, Reason};

/// The size of a model's weights, read from the headers of its
/// safetensors files before they load.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct WeightsSize {
    /// How many numbers the weights hold, all tensors together.
    pub(crate) elements: u64,
    /// The bytes of the largest tensor, in the type it is stored in.
    pub(crate) largest_tensor_bytes: u64,
}

impl WeightsSize {
    /// Counts one more tensor of `elements` numbers, stored in
    /// `stored_bytes` bytes.
    pub(crate) fn add_tensor(&mut self, elements: u64, stored_bytes: u64) {
        self.elements = self.elements.saturating_add(elements);
        self.largest_tensor_bytes = self.largest_tensor_bytes.max(stored_bytes);
    }
}

/// The shape of a model's attention, which decides the memory a reply
/// takes.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct AttentionShape {
    /// How many layers the model has.
    pub(crate) layers: u64,
    /// How many attention heads each layer has.
    pub(crate) heads: u64,
    /// How many key and value heads each layer has: fewer than `heads`
    /// when heads share them (grouped-query attention).
    pub(crate) kv_heads: u64,
    /// How many numbers each head works with.
    pub(crate) head_dim: u64,
}

/// The memory, in bytes, a model needs to load and to write a reply
/// whose conversation fills the context window, with its weights
/// converted to a type of `dtype_bytes` bytes.
///
/// An estimate of what cannot be given back while the model runs. The
/// weights files themselves are not counted: they are mapped into memory,
/// so the system drops their pages when it needs room, and reads them
/// again if it must.
pub(crate) fn needed_bytes(
    weights: WeightsSize,
    dtype_bytes: u64,
    attention: AttentionShape,
    context_tokens: u64,
) -> u64 {
    let converted_weights = weights.elements.saturating_mul(dtype_bytes);
    // A weight is read as stored, then converted: for a moment both
    // copies exist, the stored one at most as large as the largest tensor.
    let conversion = weights.largest_tensor_bytes;
    // Each layer keeps a key and a value for every token of the window.
    let keys_and_values = [
        2,
        attention.layers,
        attention.kv_heads,
        attention.head_dim,
        context_tokens,
        dtype_bytes,
    ];
    // Reading a conversation that fills the window, each head scores every
    // token against every other, then turns the scores into weights: two
    // squares of the window per head, for one layer at a time.
    let attention_scores = [
        2,
        attention.heads,
        context_tokens,
        context_tokens,
        dtype_bytes,
    ];
    [
        converted_weights,
        conversion,
        product(&keys_and_values),
        product(&attention_scores),
    ]
    .into_iter()
    .fold(0, u64::saturating_add)
}

/// A count, such as a number of layers or of bytes, as the estimate
/// takes it. A usize always fits in a u64 on the targets we build.
pub(crate) fn count(value: usize) -> u64 {
    u64::try_from(value).unwrap_or(u64::MAX)
}

/// The product of `factors`, or `u64::MAX` when it is larger.
fn product(factors: &[u64]) -> u64 {
    factors.iter().copied().fold(1, u64::saturating_mul)
}

/// Refuses a model that needs more memory than the computer has to spare.
///
/// When the system does not say how much it has to spare, the model is let
/// through: refusing every model would be worse than the risk.
pub(crate) fn check_fits(
    needed_bytes: u64,
    available_bytes: Option<u64>,
) -> Result<(), InferenceError> {
    match available_bytes {
        Some(available_bytes) if needed_bytes > available_bytes => {
            Err(Reason::TooLarge(Some(MemoryShortage {
                needed_bytes,
                available_bytes,
            }))
            .into())
        }
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tensors_add_up_and_the_largest_is_kept() {
        let mut weights = WeightsSize::default();

        weights.add_tensor(100, 200);
        weights.add_tensor(1_000, 2_000);
        weights.add_tensor(10, 20);

        assert_eq!(
            weights,
            WeightsSize {
                elements: 1_110,
                largest_tensor_bytes: 2_000,
            }
        );
    }

    #[test]
    fn the_need_counts_the_weights_their_conversion_and_a_full_window() {
        let weights = WeightsSize {
            elements: 1_000,
            largest_tensor_bytes: 300,
        };
        let attention = AttentionShape {
            layers: 3,
            heads: 4,
            kv_heads: 2,
            head_dim: 8,
        };
        let f16 = 2;
        let context = 10;

        let weights_in_f16 = 1_000 * f16;
        let stored_copy_of_the_largest = 300;
        let keys_and_values = 2 * 3 * 2 * 8 * context * f16;
        let scores_and_their_softmax = 2 * 4 * context * context * f16;
        assert_eq!(
            needed_bytes(weights, f16, attention, context),
            weights_in_f16
                + stored_copy_of_the_largest
                + keys_and_values
                + scores_and_their_softmax
        );
    }

    #[test]
    fn a_need_too_large_to_count_saturates() {
        let weights = WeightsSize {
            elements: u64::MAX,
            largest_tensor_bytes: u64::MAX,
        };

        assert_eq!(
            needed_bytes(weights, 4, AttentionShape::default(), 1),
            u64::MAX
        );
    }

    #[test]
    fn a_model_that_fits_in_the_memory_to_spare_passes() {
        assert_eq!(check_fits(1_000, Some(4_000)), Ok(()));
        assert_eq!(check_fits(4_000, Some(4_000)), Ok(()));
    }

    #[test]
    fn a_model_larger_than_the_memory_to_spare_is_refused_with_both_counts() {
        assert_eq!(
            check_fits(5_000, Some(4_000)),
            Err(Reason::TooLarge(Some(MemoryShortage {
                needed_bytes: 5_000,
                available_bytes: 4_000,
            }))
            .into())
        );
    }

    #[test]
    fn a_model_passes_when_the_system_does_not_say_what_it_has_to_spare() {
        assert_eq!(check_fits(u64::MAX, None), Ok(()));
    }
}
