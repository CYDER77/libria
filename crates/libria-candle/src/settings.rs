use std::num::NonZeroU32;

/// How the candle engine runs models on this machine. These settings
/// depend on the hardware, not on the conversation, so they are given once
/// when the engine is built and apply to every model it loads.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CandleSettings {
    /// The most tokens the model reads and writes for one reply: the whole
    /// conversation plus the reply. It is capped at the length the model
    /// was trained on, and a model that lacks the memory for it is refused.
    ///
    /// `None`, the default, opens for each model the longest window that
    /// suits it and leaves the computer a margin
    /// ([`libria_domain::ConversationMemory::window_within`]).
    pub context_size: Option<NonZeroU32>,
}
