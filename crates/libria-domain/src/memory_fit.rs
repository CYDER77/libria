/// Whether a model file is likely to fit in an amount of memory, as
/// [`estimate_memory_fit`] guesses it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MemoryFit {
    /// The weights and the working memory around them fit.
    Fits,
    /// The weights fit, but with too little room left for the working
    /// memory: the model may load and then be slow, or fail on a long
    /// conversation.
    Tight,
    /// The weights alone are larger than the memory.
    TooLarge,
}

/// Estimates whether a model file of `file_size_bytes` bytes fits in
/// `memory_bytes` bytes of memory: the free RAM, or the free video memory
/// for a model run on the GPU.
///
/// This is an estimate, not a promise. It counts the weights as the size
/// of the file, since a GGUF file holds them as they are loaded, plus a
/// fifth of that for the working memory: the context's key-value cache
/// and the buffers of the computation. A fifth is about what a 0.5B to 8B
/// model needs with a context of a few thousand tokens. It does not know:
/// - the context length actually used: the cache grows with it, so a very
///   long context needs more;
/// - the model's architecture, which changes the size of the cache per
///   token several times over;
/// - how llama.cpp loads the file: it maps it into memory, so a model
///   said to be too large may still load, then run very slowly as the
///   system reads it back from disk;
/// - a model split between the GPU and the CPU;
/// - what other programs will take or give back once it is loaded.
pub fn estimate_memory_fit(file_size_bytes: u64, memory_bytes: u64) -> MemoryFit {
    let working_memory = file_size_bytes / 5;
    // `checked_sub` gives `None` when the weights alone are larger. Comparing
    // with what is left, rather than adding, cannot overflow.
    match memory_bytes.checked_sub(file_size_bytes) {
        None => MemoryFit::TooLarge,
        Some(left) if left < working_memory => MemoryFit::Tight,
        Some(_) => MemoryFit::Fits,
    }
}

/// The memory a model of `file_size_bytes` bytes of weights likely needs,
/// as [`estimate_memory_fit`] counts it: its weights and a fifth more, to
/// tell the user how far it is from the memory they have.
pub fn estimate_memory_needed(file_size_bytes: u64) -> u64 {
    file_size_bytes.saturating_add(file_size_bytes / 5)
}

/// How far a model is from the memory there is for it.
///
/// The fields are public because it is plain data: no rule links them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MemoryShortage {
    /// The least memory the model needs, in bytes.
    pub needed_bytes: u64,
    /// What the machine had to spare for it, in bytes.
    pub available_bytes: u64,
}

#[cfg(test)]
mod tests {
    use super::*;

    const GIB: u64 = 1024 * 1024 * 1024;

    #[test]
    fn a_file_with_room_for_its_working_memory_fits() {
        assert_eq!(estimate_memory_fit(4 * GIB, 16 * GIB), MemoryFit::Fits);
    }

    #[test]
    fn a_file_with_exactly_its_working_memory_fits() {
        // 10 GiB of weights and a fifth more, 2 GiB, for the working memory.
        assert_eq!(estimate_memory_fit(10 * GIB, 12 * GIB), MemoryFit::Fits);
    }

    #[test]
    fn a_file_whose_weights_fit_without_their_working_memory_is_tight() {
        assert_eq!(
            estimate_memory_fit(10 * GIB, 12 * GIB - 1),
            MemoryFit::Tight
        );
        assert_eq!(estimate_memory_fit(10 * GIB, 10 * GIB), MemoryFit::Tight);
    }

    #[test]
    fn a_file_larger_than_the_memory_is_too_large() {
        assert_eq!(
            estimate_memory_fit(10 * GIB, 10 * GIB - 1),
            MemoryFit::TooLarge
        );
        assert_eq!(estimate_memory_fit(10 * GIB, 0), MemoryFit::TooLarge);
    }

    #[test]
    fn an_enormous_file_does_not_overflow_the_estimate() {
        assert_eq!(estimate_memory_fit(u64::MAX, u64::MAX), MemoryFit::Tight);
    }

    #[test]
    fn the_memory_needed_is_the_weights_and_a_fifth_more() {
        assert_eq!(estimate_memory_needed(10 * GIB), 12 * GIB);
        assert_eq!(estimate_memory_needed(u64::MAX), u64::MAX);
    }

    #[test]
    fn exactly_the_memory_needed_fits_and_less_does_not() {
        let needed = estimate_memory_needed(10 * GIB);

        assert_eq!(estimate_memory_fit(10 * GIB, needed), MemoryFit::Fits);
        assert_eq!(estimate_memory_fit(10 * GIB, needed - 1), MemoryFit::Tight);
    }
}
