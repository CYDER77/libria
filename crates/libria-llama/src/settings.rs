use std::num::NonZeroU32;

/// How the llama.cpp engine runs models on this machine. These settings
/// depend on the hardware, not on the conversation, so they are given once
/// when the engine is built and apply to every model it loads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LlamaSettings {
    /// How many of the model's layers run on the GPU; the others run on
    /// the CPU. More layers on the GPU is faster but needs more video
    /// memory. 0 keeps the whole model on the CPU, and any number above the
    /// model's layer count, such as [`LlamaSettings::ALL_GPU_LAYERS`],
    /// offloads every layer. Ignored when the crate is built without a GPU
    /// feature (`cuda` or `vulkan`).
    pub gpu_layers: u32,
    /// The most tokens the model reads and writes for one reply: the whole
    /// conversation plus the reply. A bigger window keeps longer
    /// conversations but takes more memory. It is capped at the length the
    /// model was trained on.
    pub context_size: NonZeroU32,
    /// How many CPU threads read the conversation and write the reply.
    /// One per physical core is fastest: measured on a 12-core processor
    /// with a 10 GB model, 12 threads read and write about twice as fast
    /// as 4, and more threads than cores add nothing, or slow the writing.
    pub threads: NonZeroU32,
}

impl LlamaSettings {
    /// A layer count that offloads every layer, whatever the model.
    pub const ALL_GPU_LAYERS: u32 = u32::MAX;
    /// Context window used when the user sets none: room for a long
    /// conversation with a small memory cost on the models LibrIA targets.
    pub const DEFAULT_CONTEXT_SIZE: NonZeroU32 = match NonZeroU32::new(4096) {
        Some(size) => size,
        // Never taken, as 4096 is not zero; spelled out because the code
        // rules forbid `unwrap`, even in a constant.
        None => NonZeroU32::MIN,
    };
    /// Threads used when the caller does not know the machine: llama.cpp's
    /// own default, which leaves most cores of a recent processor idle.
    pub const DEFAULT_THREADS: NonZeroU32 = match NonZeroU32::new(4) {
        Some(threads) => threads,
        // Never taken, as 4 is not zero.
        None => NonZeroU32::MIN,
    };
}

impl Default for LlamaSettings {
    /// Every layer on the GPU, like llama.cpp itself does by default: a
    /// CPU-only build ignores it, and a GPU build is as fast as it can be.
    /// Lower `gpu_layers` when the model does not fit in video memory.
    /// Set `threads` to the machine's physical cores when they are known.
    fn default() -> Self {
        Self {
            gpu_layers: Self::ALL_GPU_LAYERS,
            context_size: Self::DEFAULT_CONTEXT_SIZE,
            threads: Self::DEFAULT_THREADS,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn by_default_every_layer_goes_to_the_gpu_when_there_is_one() {
        assert_eq!(
            LlamaSettings::default().gpu_layers,
            LlamaSettings::ALL_GPU_LAYERS
        );
    }

    #[test]
    fn the_default_context_window_is_4096_tokens() {
        assert_eq!(LlamaSettings::default().context_size.get(), 4096);
    }

    #[test]
    fn by_default_the_cpu_work_runs_on_four_threads_as_in_llama_cpp() {
        assert_eq!(LlamaSettings::default().threads.get(), 4);
    }
}
