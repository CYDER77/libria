use crate::{MaxTokens, MemoryShortage};

/// The shortest context window worth loading a model for, in tokens: room
/// for a long exchange with a model that thinks. A model that lacks the
/// memory for it is refused. The maintainer's choice (task 4b.8).
pub const SHORTEST_CONTEXT: u32 = 16_384;

/// The least memory left to the other programs, in bytes, on a computer
/// that has little.
const LEAST_MARGIN: u64 = 1024 * 1024 * 1024;

/// The memory to leave free beside a model, of a memory of `total_bytes`
/// bytes (the computer's, or a graphics card's own): a tenth of it, 1 GiB at
/// least, for the programs the user opens next.
///
/// It only shortens the context window. A model that fits without it alone
/// is loaded all the same, with the shortest window.
pub fn memory_margin(total_bytes: u64) -> u64 {
    (total_bytes / 10).max(LEAST_MARGIN)
}

/// What the conversations a model holds take in memory, and how long they
/// may be. A fact set to `None` is not known. The default knows nothing.
///
/// The fields are public because it is plain data: no rule links them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ConversationMemory {
    /// The bytes each token of a conversation takes.
    pub bytes_per_token: Option<u64>,
    /// The longest conversation the model was trained to read, in tokens.
    pub trained_context: Option<u32>,
}

impl ConversationMemory {
    /// The shortest window worth loading this model for:
    /// [`SHORTEST_CONTEXT`], or all it was trained to read when that is less.
    pub fn shortest_context(&self) -> u32 {
        self.trained_context
            .filter(|trained| *trained > 0)
            .map_or(SHORTEST_CONTEXT, |trained| trained.min(SHORTEST_CONTEXT))
    }

    /// The bytes of a conversation that fills the shortest window, when
    /// known.
    pub fn shortest_bytes(&self) -> Option<u64> {
        let tokens = u64::from(self.shortest_context());
        self.bytes_per_token
            .map(|bytes| bytes.saturating_mul(tokens))
    }

    /// The context window to open for this model, in tokens: the longest it
    /// was trained to read, shortened to what fits in `available_bytes` of
    /// memory beside `fixed_bytes`, all the model takes whatever the length
    /// of the conversation, with `margin_bytes` left free.
    ///
    /// Never less than the shortest window, for which the margin is given up;
    /// when even that does not fit, by how much. A model that does not say
    /// what it was trained for, or what a token takes, gets the shortest.
    pub fn window_within(
        &self,
        fixed_bytes: u64,
        available_bytes: u64,
        margin_bytes: u64,
    ) -> Result<u32, MemoryShortage> {
        if let Some(shortage) = self.shortage(fixed_bytes, available_bytes) {
            return Err(shortage);
        }
        let shortest = self.shortest_context();
        let (Some(bytes_per_token), Some(trained)) = (self.bytes_per_token, self.trained_context)
        else {
            return Ok(shortest);
        };
        let room = available_bytes
            .saturating_sub(margin_bytes)
            .saturating_sub(fixed_bytes);
        // A token that takes nothing leaves the model all it can read.
        let fitting = room
            .checked_div(bytes_per_token)
            .map_or(u32::MAX, |tokens| u32::try_from(tokens).unwrap_or(u32::MAX));
        Ok(fitting.min(trained).max(shortest))
    }

    /// By how much a model that takes `fixed_bytes` whatever the length of
    /// the conversation lacks the memory for the shortest window; `None` when
    /// it may fit.
    ///
    /// Counts only what is known, so as never to refuse a model that would
    /// run.
    pub fn shortage(&self, fixed_bytes: u64, available_bytes: u64) -> Option<MemoryShortage> {
        let conversation = self.shortest_bytes().unwrap_or(0);
        let needed_bytes = fixed_bytes.saturating_add(conversation);
        (needed_bytes > available_bytes).then_some(MemoryShortage {
            needed_bytes,
            available_bytes,
        })
    }
}

/// The sizes of a model's attention, the same in all its layers, from which
/// follows what a conversation takes in its memory.
///
/// The fields are public because it is plain data: no rule links them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AttentionShape {
    /// How many layers the model has.
    pub layers: u64,
    /// How many heads of each layer keep a key and a value of their own for
    /// each token (its key-value heads).
    pub kept_heads: u64,
    /// How many numbers a key, or a value, is made of.
    pub head_size: u64,
}

impl AttentionShape {
    /// The bytes each token of a conversation takes, when each number is
    /// kept on `number_bytes` bytes: a key and a value per head and layer.
    pub fn bytes_per_token(&self, number_bytes: u64) -> u64 {
        [self.kept_heads, self.head_size, 2, number_bytes]
            .into_iter()
            .fold(self.layers, u64::saturating_mul)
    }
}

/// How much of the context window a conversation takes: what the model
/// reads to write its next reply.
///
/// The fields are public because it is plain data: no rule links them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ContextUse {
    /// The tokens of the conversation, as the model reads it.
    pub tokens: u32,
    /// The size of the window, in tokens.
    pub window: u32,
    /// The longest reply allowed.
    pub longest_reply: MaxTokens,
}

impl ContextUse {
    /// Whether the longest reply no longer fits after the conversation: the
    /// next one may be cut. The time to warn the user, before the window is
    /// full.
    pub fn is_nearly_full(&self) -> bool {
        self.tokens.saturating_add(self.longest_reply.value()) > self.window
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GIB: u64 = 1024 * 1024 * 1024;

    /// A model of 64 KiB per token, trained on `trained` tokens.
    fn trained_on(trained: u32) -> ConversationMemory {
        ConversationMemory {
            bytes_per_token: Some(64 * 1024),
            trained_context: Some(trained),
        }
    }

    #[test]
    fn a_tenth_of_the_memory_is_left_free_and_one_gibibyte_at_least() {
        assert_eq!(memory_margin(60 * GIB), 6 * GIB);
        assert_eq!(memory_margin(10 * GIB), GIB);
        assert_eq!(memory_margin(4 * GIB), GIB);
        assert_eq!(memory_margin(0), GIB);
    }

    #[test]
    fn a_model_trained_on_less_than_the_shortest_window_is_held_to_its_own() {
        assert_eq!(trained_on(262_144).shortest_context(), 16_384);
        assert_eq!(trained_on(8_192).shortest_context(), 8_192);
        assert_eq!(
            ConversationMemory::default().shortest_context(),
            SHORTEST_CONTEXT
        );
        // A file may say anything; a window of no token is none.
        assert_eq!(trained_on(0).shortest_context(), SHORTEST_CONTEXT);
    }

    #[test]
    fn the_shortest_conversation_is_weighed_when_a_token_is_known() {
        assert_eq!(trained_on(262_144).shortest_bytes(), Some(GIB));
        assert_eq!(trained_on(8_192).shortest_bytes(), Some(GIB / 2));
        assert_eq!(ConversationMemory::default().shortest_bytes(), None);
    }

    #[test]
    fn a_model_with_all_the_memory_it_wants_gets_all_it_was_trained_on() {
        // 16 GiB for 262,144 tokens, beside 6 GiB.
        assert_eq!(
            trained_on(262_144).window_within(6 * GIB, 28 * GIB, 6 * GIB),
            Ok(262_144)
        );
        assert_eq!(
            trained_on(2_048).window_within(6 * GIB, 60 * GIB, 6 * GIB),
            Ok(2_048)
        );
    }

    #[test]
    fn the_window_is_shortened_to_leave_the_margin_free() {
        // 28 - 6 - 10 = 12 GiB for the conversation.
        assert_eq!(
            trained_on(262_144).window_within(6 * GIB, 28 * GIB, 10 * GIB),
            Ok(12 * 16_384)
        );
    }

    #[test]
    fn the_margin_is_given_up_for_the_shortest_window() {
        // Room for the shortest window to the byte, and no margin.
        assert_eq!(
            trained_on(262_144).window_within(6 * GIB, 7 * GIB, 6 * GIB),
            Ok(16_384)
        );
    }

    #[test]
    fn a_model_without_the_memory_for_the_shortest_window_is_short_of_it() {
        assert_eq!(
            trained_on(262_144).window_within(6 * GIB, 7 * GIB - 1, GIB),
            Err(MemoryShortage {
                needed_bytes: 7 * GIB,
                available_bytes: 7 * GIB - 1,
            })
        );
    }

    #[test]
    fn a_model_that_says_nothing_gets_the_shortest_window() {
        let silent = ConversationMemory::default();
        let of_unknown_size = ConversationMemory {
            bytes_per_token: None,
            ..trained_on(262_144)
        };
        let of_unknown_length = ConversationMemory {
            trained_context: None,
            ..trained_on(0)
        };

        for model in [silent, of_unknown_size, of_unknown_length] {
            assert_eq!(
                model.window_within(GIB, 60 * GIB, GIB),
                Ok(SHORTEST_CONTEXT),
                "{model:?}"
            );
        }
        assert!(silent.window_within(2 * GIB, GIB, GIB).is_err());
    }

    #[test]
    fn absurd_sizes_neither_overflow_nor_divide_by_zero() {
        let weightless = ConversationMemory {
            bytes_per_token: Some(0),
            ..trained_on(32_768)
        };
        let enormous = ConversationMemory {
            bytes_per_token: Some(u64::MAX),
            ..trained_on(32_768)
        };

        assert_eq!(weightless.window_within(GIB, 2 * GIB, 0), Ok(32_768));
        assert!(enormous.window_within(u64::MAX, u64::MAX, 0).is_ok());
        assert!(enormous.window_within(GIB, 2 * GIB, u64::MAX).is_err());
    }

    #[test]
    fn a_window_is_nearly_full_once_the_longest_reply_would_be_cut() {
        let after = |tokens| ContextUse {
            tokens,
            window: 16_384,
            longest_reply: MaxTokens::new(4_096).unwrap(),
        };

        assert!(!after(12_288).is_nearly_full());
        assert!(after(12_289).is_nearly_full());
        assert!(after(u32::MAX).is_nearly_full());
    }

    #[test]
    fn a_token_takes_a_key_and_a_value_per_head_and_layer() {
        // Qwen2.5-0.5B, in half precision.
        let qwen = AttentionShape {
            layers: 24,
            kept_heads: 2,
            head_size: 64,
        };
        let absurd = AttentionShape {
            layers: u64::MAX,
            ..qwen
        };

        assert_eq!(qwen.bytes_per_token(2), 12 * 1_024);
        assert_eq!(qwen.bytes_per_token(4), 24 * 1_024);
        assert_eq!(absurd.bytes_per_token(2), u64::MAX);
    }
}
