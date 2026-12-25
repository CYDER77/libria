use std::num::NonZeroU32;

use libria_application::ports::{InferenceError, SystemMemory};
use libria_domain::{AttentionShape, ConversationMemory, MemoryShortage, Reason, memory_margin};

use crate::network::READ_BLOCK;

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

/// The sizes of a model's attention, from which follows the memory a reply
/// takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Attention {
    /// How many attention heads each layer has.
    pub(crate) heads: u64,
    /// What they keep of a conversation, in the layers that look at all of
    /// it.
    pub(crate) kept: AttentionShape,
    /// What they keep in the layers that look only so far back.
    pub(crate) sliding: Option<Sliding>,
    /// How many numbers hold what the other layers keep, whatever the
    /// length of the conversation. They are in F32.
    pub(crate) table_numbers: u64,
}

/// What the layers that look only so far back keep.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Sliding {
    pub(crate) kept: AttentionShape,
    /// How many tokens they look at.
    pub(crate) tokens: u64,
}

/// The memory a model takes, in bytes.
///
/// An estimate of what cannot be given back while the model runs. The
/// weights files themselves are not counted: they are mapped into memory,
/// so the system drops their pages when it needs room, and reads them
/// again if it must.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Needs {
    /// Its weights: what it holds between two replies.
    pub(crate) weights_bytes: u64,
    /// The most it takes whatever the length of the conversation.
    pub(crate) fixed_bytes: u64,
    /// What a conversation takes.
    pub(crate) conversation: ConversationMemory,
}

impl Needs {
    /// Those of a model trained on conversations of `trained_context`
    /// tokens, 0 when it does not say, with its `weights` converted to a
    /// type of `dtype_bytes` bytes.
    pub(crate) fn new(
        weights: WeightsSize,
        dtype_bytes: u64,
        attention: Attention,
        trained_context: usize,
    ) -> Self {
        let weights_bytes = weights.elements.saturating_mul(dtype_bytes);
        let Attention {
            heads,
            kept,
            sliding,
            table_numbers,
        } = attention;
        // For one layer at a time, every head is given the keys and values
        // that several share; and it scores each token of the block it reads
        // against the whole conversation, then turns the scores into weights.
        let shared_out = product(&[2, heads, kept.head_size, dtype_bytes]);
        let scores = product(&[2, heads, count(READ_BLOCK), dtype_bytes]);
        let bytes_per_token = kept
            .bytes_per_token(dtype_bytes)
            .saturating_add(shared_out)
            .saturating_add(scores);
        // The block being read joins the tokens such a layer keeps.
        let sliding_bytes = sliding.map_or(0, |Sliding { kept, tokens }| {
            let tokens = tokens.saturating_add(count(READ_BLOCK));
            let tokens = tokens.min(count(trained_context));
            kept.bytes_per_token(dtype_bytes).saturating_mul(tokens)
        });
        Self {
            weights_bytes,
            // A weight is read as stored, then converted: for a moment both
            // copies exist.
            fixed_bytes: weights_bytes
                .saturating_add(weights.largest_tensor_bytes)
                .saturating_add(sliding_bytes)
                .saturating_add(table_numbers.saturating_mul(4)),
            conversation: ConversationMemory {
                bytes_per_token: Some(bytes_per_token),
                trained_context: u32::try_from(trained_context)
                    .ok()
                    .filter(|tokens| *tokens > 0),
            },
        }
    }

    /// The context window to open, in tokens, on a computer with this
    /// `room`: the one `asked` for, up to what the model was trained on, or
    /// the one that suits both. Refuses a model that lacks the memory for it.
    ///
    /// When the system does not say how much it has to spare, the model is
    /// let through: refusing every model would be worse than the risk.
    pub(crate) fn window(
        &self,
        asked: Option<NonZeroU32>,
        room: Room,
    ) -> Result<u32, InferenceError> {
        let window = match (asked, room.available_bytes) {
            (Some(asked), available) => self.window_asked(asked.get(), available),
            (None, None) => Ok(self.conversation.shortest_context()),
            (None, Some(available)) => {
                let margin = memory_margin(room.total_bytes.unwrap_or(available));
                self.conversation
                    .window_within(self.fixed_bytes, available, margin)
            }
        };
        window.map_err(|shortage| Reason::TooLarge(Some(shortage)).into())
    }

    fn window_asked(&self, asked: u32, available: Option<u64>) -> Result<u32, MemoryShortage> {
        let window = self
            .conversation
            .trained_context
            .map_or(asked, |trained| trained.min(asked));
        let bytes_per_token = self.conversation.bytes_per_token.unwrap_or_default();
        let needed_bytes = bytes_per_token
            .saturating_mul(u64::from(window))
            .saturating_add(self.fixed_bytes);
        match available {
            Some(available_bytes) if needed_bytes > available_bytes => Err(MemoryShortage {
                needed_bytes,
                available_bytes,
            }),
            _ => Ok(window),
        }
    }
}

/// The memory the computer has, as far as the system says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Room {
    /// What it has to spare.
    pub(crate) available_bytes: Option<u64>,
    /// All it has.
    pub(crate) total_bytes: Option<u64>,
}

impl Room {
    /// What `memory` says now.
    pub(crate) fn in_memory(memory: &dyn SystemMemory) -> Self {
        Self {
            available_bytes: memory.available_bytes(),
            total_bytes: memory.total_bytes(),
        }
    }

    /// The same, once `freed_bytes` more are given back.
    pub(crate) fn with(self, freed_bytes: u64) -> Self {
        Self {
            available_bytes: self
                .available_bytes
                .map(|bytes| bytes.saturating_add(freed_bytes)),
            ..self
        }
    }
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

#[cfg(test)]
mod tests {
    use libria_domain::SHORTEST_CONTEXT;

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

    /// 1,000 weights, and an attention small enough to count by hand.
    fn needs() -> Needs {
        let weights = WeightsSize {
            elements: 1_000,
            largest_tensor_bytes: 300,
        };
        let attention = Attention {
            heads: 4,
            kept: AttentionShape {
                layers: 3,
                kept_heads: 2,
                head_size: 8,
            },
            sliding: None,
            table_numbers: 0,
        };
        Needs::new(weights, 2, attention, 100_000)
    }

    /// What each token of a conversation takes in [`needs`].
    const PER_TOKEN: u64 = {
        let keys_and_values = 2 * 3 * 2 * 8 * 2;
        let shared_out_to_every_head = 2 * 4 * 8 * 2;
        let scores_and_their_softmax = 2 * 4 * 256 * 2;
        keys_and_values + shared_out_to_every_head + scores_and_their_softmax
    };

    fn no_attention() -> Attention {
        Attention {
            heads: 0,
            kept: AttentionShape {
                layers: 0,
                kept_heads: 0,
                head_size: 0,
            },
            sliding: None,
            table_numbers: 0,
        }
    }

    /// A computer with `available_bytes` to spare of `total_bytes`.
    fn room(available_bytes: u64, total_bytes: u64) -> Room {
        Room {
            available_bytes: Some(available_bytes),
            total_bytes: Some(total_bytes),
        }
    }

    const GIB: u64 = 1024 * 1024 * 1024;

    fn asked(tokens: u32) -> Option<NonZeroU32> {
        NonZeroU32::new(tokens)
    }

    fn too_large(needed_bytes: u64, available_bytes: u64) -> InferenceError {
        Reason::TooLarge(Some(MemoryShortage {
            needed_bytes,
            available_bytes,
        }))
        .into()
    }

    #[test]
    fn the_weights_are_held_and_each_token_takes_its_share() {
        let needs = needs();

        assert_eq!(needs.weights_bytes, 1_000 * 2);
        // Beside them, for a moment, the largest one as it is stored.
        assert_eq!(needs.fixed_bytes, 1_000 * 2 + 300);
        assert_eq!(needs.conversation.bytes_per_token, Some(PER_TOKEN));
        assert_eq!(needs.conversation.trained_context, Some(100_000));
    }

    #[test]
    fn a_layer_that_looks_only_so_far_back_takes_no_more_as_the_conversation_grows() {
        let sliding = Attention {
            sliding: Some(Sliding {
                kept: AttentionShape {
                    layers: 5,
                    kept_heads: 2,
                    head_size: 8,
                },
                tokens: 1_000,
            }),
            table_numbers: 10,
            ..no_attention()
        };

        let needs = |trained| Needs::new(WeightsSize::default(), 2, sliding, trained);

        // Keys and values, in the 1,000 tokens it sees and the block read.
        let kept_per_token = 2 * 5 * 2 * 8 * 2;
        assert_eq!(needs(100_000).fixed_bytes, 1_256 * kept_per_token + 10 * 4);
        assert_eq!(needs(100_000).conversation.bytes_per_token, Some(0));
        // Never more than the longest conversation.
        assert_eq!(needs(500).fixed_bytes, 500 * kept_per_token + 10 * 4);
    }

    #[test]
    fn the_window_is_all_the_model_was_trained_on_when_it_fits() {
        assert_eq!(needs().window(None, room(60 * GIB, 60 * GIB)), Ok(100_000));
    }

    #[test]
    fn the_window_is_shortened_to_leave_the_margin_free() {
        let conversation = 20_000 * PER_TOKEN;
        let available = 6 * GIB + needs().fixed_bytes + conversation;

        assert_eq!(needs().window(None, room(available, 60 * GIB)), Ok(20_000));
    }

    #[test]
    fn a_model_without_room_for_the_shortest_window_is_refused_with_both_counts() {
        let needed = needs().fixed_bytes + u64::from(SHORTEST_CONTEXT) * PER_TOKEN;

        assert_eq!(
            needs().window(None, room(needed, 60 * GIB)),
            Ok(SHORTEST_CONTEXT)
        );
        assert_eq!(
            needs().window(None, room(needed - 1, 60 * GIB)),
            Err(too_large(needed, needed - 1))
        );
    }

    #[test]
    fn a_computer_that_does_not_say_what_it_has_gets_the_shortest_window() {
        let silent = Room {
            available_bytes: None,
            total_bytes: None,
        };

        assert_eq!(needs().window(None, silent), Ok(SHORTEST_CONTEXT));
        assert_eq!(needs().window(asked(50_000), silent), Ok(50_000));
    }

    #[test]
    fn a_window_asked_for_is_opened_up_to_what_the_model_was_trained_on() {
        let plenty = room(60 * GIB, 60 * GIB);

        assert_eq!(needs().window(asked(40), plenty), Ok(40));
        assert_eq!(needs().window(asked(200_000), plenty), Ok(100_000));
    }

    #[test]
    fn a_window_asked_for_that_does_not_fit_is_refused_not_shortened() {
        let needed = needs().fixed_bytes + 40 * PER_TOKEN;

        assert_eq!(needs().window(asked(40), room(needed, GIB)), Ok(40));
        assert_eq!(
            needs().window(asked(40), room(needed - 1, GIB)),
            Err(too_large(needed, needed - 1))
        );
    }

    #[test]
    fn what_another_model_gives_back_is_room_too() {
        assert_eq!(room(GIB, 4 * GIB).with(GIB), room(2 * GIB, 4 * GIB));
        assert_eq!(room(u64::MAX, GIB).with(GIB), room(u64::MAX, GIB));
    }

    #[test]
    fn a_model_that_does_not_say_what_it_was_trained_on_gets_the_shortest_window() {
        let needs = Needs::new(WeightsSize::default(), 2, no_attention(), 0);

        assert_eq!(needs.conversation.trained_context, None);
        assert_eq!(
            needs.window(None, room(60 * GIB, 60 * GIB)),
            Ok(SHORTEST_CONTEXT)
        );
    }

    #[test]
    fn a_need_too_large_to_count_saturates() {
        let weights = WeightsSize {
            elements: u64::MAX,
            largest_tensor_bytes: u64::MAX,
        };

        let needs = Needs::new(weights, 4, no_attention(), 1);

        assert_eq!(needs.fixed_bytes, u64::MAX);
    }
}
