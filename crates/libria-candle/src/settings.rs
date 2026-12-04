use std::num::NonZeroU32;

/// How the candle engine runs models on this machine. These settings
/// depend on the hardware, not on the conversation, so they are given once
/// when the engine is built and apply to every model it loads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CandleSettings {
    /// The most tokens the model reads and writes for one reply: the whole
    /// conversation plus the reply. It is capped at the length the model
    /// was trained on. A bigger window keeps longer conversations but takes
    /// more memory, which the engine checks before loading a model: a
    /// conversation that fills the window must fit.
    pub context_size: NonZeroU32,
}

impl CandleSettings {
    /// Context window used when the user sets none, the same as for GGUF
    /// models: room for a long conversation with a small memory cost on
    /// the models LibrIA targets.
    pub const DEFAULT_CONTEXT_SIZE: NonZeroU32 = match NonZeroU32::new(4096) {
        Some(size) => size,
        // Never taken, as 4096 is not zero; spelled out because the code
        // rules forbid `unwrap`, even in a constant.
        None => NonZeroU32::MIN,
    };
}

impl Default for CandleSettings {
    fn default() -> Self {
        Self {
            context_size: Self::DEFAULT_CONTEXT_SIZE,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_default_context_window_is_4096_tokens() {
        assert_eq!(CandleSettings::default().context_size.get(), 4096);
    }
}
