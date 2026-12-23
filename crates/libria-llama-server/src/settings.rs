use std::num::NonZeroU32;
use std::time::Duration;

use libria_domain::MaxTokens;

/// How the server runs models on this machine. Given once, when the engine
/// is built, and applied to every model it loads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LlamaServerSettings {
    /// The most tokens the model reads and writes for one reply: the whole
    /// conversation plus the reply. Always chosen here: left to itself, the
    /// server takes the longest the model was trained for, which may fill
    /// the memory (ADR 0002). The server caps it at that length.
    pub context_size: NonZeroU32,
    /// The most tokens a model may think for before it has to answer: its
    /// reasoning counts in the length of the reply
    /// ([`GenerationParams::max_tokens`]), which could leave no room for an
    /// answer. Not applied to the models whose replies it would break (ADR
    /// 0002).
    ///
    /// [`GenerationParams::max_tokens`]: libria_domain::GenerationParams::max_tokens
    pub reasoning_budget: u32,
    /// The most memory, in MiB, the server keeps conversations set aside
    /// in, so that going back to one does not read it again from the start.
    pub prompt_cache_mib: u32,
    /// How long a model may take to load before the server is stopped.
    pub ready_timeout: Duration,
    /// How long the server may say nothing while it writes a reply before it
    /// is stopped. It sends a sign of life every few seconds even while it
    /// reads a long conversation, so silence means that it hangs.
    pub silence_timeout: Duration,
    /// How long the server may take to stop once asked, before it is
    /// killed.
    pub stop_timeout: Duration,
}

impl LlamaServerSettings {
    /// Context window used when the user sets none: room for a long
    /// conversation, with a small memory cost on the models LibrIA targets.
    pub const DEFAULT_CONTEXT_SIZE: NonZeroU32 = match NonZeroU32::new(4096) {
        Some(size) => size,
        // Never taken, as 4096 is not zero; spelled out because the code
        // rules forbid `unwrap`, even in a constant.
        None => NonZeroU32::MIN,
    };
}

impl Default for LlamaServerSettings {
    /// Half of the longest reply for the reasoning, half for the answer.
    /// Ten minutes to load: a model of dozens of gigabytes on a slow disk.
    /// A quarter of the server's own 8 GiB for conversations set aside,
    /// which is still several long ones.
    fn default() -> Self {
        Self {
            context_size: Self::DEFAULT_CONTEXT_SIZE,
            reasoning_budget: MaxTokens::DEFAULT / 2,
            prompt_cache_mib: 2048,
            ready_timeout: Duration::from_secs(600),
            silence_timeout: Duration::from_secs(60),
            stop_timeout: Duration::from_secs(5),
        }
    }
}
