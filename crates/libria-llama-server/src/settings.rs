use std::num::NonZeroU32;
use std::time::Duration;

/// How the server runs models on this machine. Given once, when the engine
/// is built, and applied to every model it loads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LlamaServerSettings {
    /// The context window of every model, in tokens: the whole conversation
    /// plus the reply. The server caps it at what the model was trained for.
    ///
    /// `None` has the server choose for each model: all it was trained for,
    /// shortened to leave the memory LibrIA says (`memory_margin`), but never
    /// under the shortest window worth loading a model for.
    pub context_size: Option<NonZeroU32>,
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

impl Default for LlamaServerSettings {
    /// A window that suits each model and this machine. Ten minutes to load:
    /// a model of dozens of gigabytes on a slow disk. A quarter of the
    /// server's own 8 GiB for conversations set aside, which is still
    /// several long ones.
    fn default() -> Self {
        Self {
            context_size: None,
            prompt_cache_mib: 2048,
            ready_timeout: Duration::from_secs(600),
            silence_timeout: Duration::from_secs(60),
            stop_timeout: Duration::from_secs(5),
        }
    }
}
