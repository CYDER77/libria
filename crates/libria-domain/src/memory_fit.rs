use crate::{ConversationMemory, memory_margin};

/// Whether a model is likely to fit in an amount of memory, as
/// [`estimate_memory_fit`] guesses it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MemoryFit {
    /// The model fits with the shortest context window worth having, and
    /// leaves the other programs their margin.
    Fits,
    /// It fits only by taking that margin: it loads, with the shortest
    /// window, and the computer may slow down.
    Tight,
    /// It does not fit, even with the shortest window.
    TooLarge,
}

/// What a model takes beside its weights and the conversation, in bytes:
/// the buffers of the computation. llama.cpp's own estimate says 0.3 to
/// 0.8 GiB for models of 3 to 30 billion parameters (b13368).
const WORKING_MEMORY: u64 = 512 * 1024 * 1024;

/// Estimates whether a model whose weights take `weights_bytes` bytes, and
/// its conversations what `conversation` says, fits in the
/// `available_bytes` a computer of `total_bytes` of memory has to spare.
///
/// By the rules a load follows, so that a model said to fit loads with a
/// useful window: the shortest one worth having
/// ([`ConversationMemory::shortest_context`]) counts as needed, and
/// [`memory_margin`] must be left free.
///
/// This is an estimate, not a promise. It does not know:
/// - a graphics card with memory of its own, which would hold a part;
/// - what other programs will take or give back once it is loaded.
pub fn estimate_memory_fit(
    weights_bytes: u64,
    conversation: &ConversationMemory,
    available_bytes: u64,
    total_bytes: u64,
) -> MemoryFit {
    let needed = estimate_memory_needed(weights_bytes, conversation);
    // `checked_sub` gives `None` when the model needs more. Comparing with
    // what is left, rather than adding, cannot overflow.
    match available_bytes.checked_sub(needed) {
        None => MemoryFit::TooLarge,
        Some(left) if left < memory_margin(total_bytes) => MemoryFit::Tight,
        Some(_) => MemoryFit::Fits,
    }
}

/// The memory a model likely needs to run with the shortest context window
/// worth having, as [`estimate_memory_fit`] counts it, to tell the user how
/// far it is from the memory they have.
///
/// When what a token takes is not known, a fifth of the weights stands for
/// the conversation and the buffers.
pub fn estimate_memory_needed(weights_bytes: u64, conversation: &ConversationMemory) -> u64 {
    let beside = conversation
        .shortest_bytes()
        .map_or(weights_bytes / 5, |bytes| {
            bytes.saturating_add(WORKING_MEMORY)
        });
    weights_bytes.saturating_add(beside)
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

    /// A model whose shortest conversation takes 1 GiB.
    const KNOWN: ConversationMemory = ConversationMemory {
        bytes_per_token: Some(64 * 1024),
        trained_context: Some(262_144),
    };

    #[test]
    fn a_model_needs_its_weights_its_buffers_and_the_shortest_conversation() {
        assert_eq!(
            estimate_memory_needed(6 * GIB, &KNOWN),
            7 * GIB + WORKING_MEMORY
        );
        assert_eq!(estimate_memory_needed(u64::MAX, &KNOWN), u64::MAX);
    }

    #[test]
    fn a_fifth_of_the_weights_stands_for_a_conversation_not_known() {
        let unknown = ConversationMemory::default();

        assert_eq!(estimate_memory_needed(10 * GIB, &unknown), 12 * GIB);
        assert_eq!(estimate_memory_needed(u64::MAX, &unknown), u64::MAX);
    }

    #[test]
    fn a_model_fits_when_it_leaves_the_margin_free_to_the_byte() {
        let needed = estimate_memory_needed(6 * GIB, &KNOWN);
        let margin = 3 * GIB;
        let fit = |available| estimate_memory_fit(6 * GIB, &KNOWN, available, 30 * GIB);

        assert_eq!(fit(30 * GIB), MemoryFit::Fits);
        assert_eq!(fit(needed + margin), MemoryFit::Fits);
        assert_eq!(fit(needed + margin - 1), MemoryFit::Tight);
        assert_eq!(fit(needed), MemoryFit::Tight);
        assert_eq!(fit(needed - 1), MemoryFit::TooLarge);
        assert_eq!(fit(0), MemoryFit::TooLarge);
    }

    #[test]
    fn a_model_said_to_fit_gets_a_window_beside_the_margin() {
        // What a load would find, for every memory the estimate accepts.
        for available in (0..40).map(|gibibytes| gibibytes * GIB) {
            let fit = estimate_memory_fit(6 * GIB, &KNOWN, available, 40 * GIB);
            let window = KNOWN.window_within(6 * GIB, available, 4 * GIB);

            if fit == MemoryFit::Fits {
                assert!(window.is_ok_and(|tokens| tokens >= 16_384), "{available}");
                assert!(available >= 6 * GIB + 4 * GIB + GIB, "{available}");
            }
        }
    }

    #[test]
    fn enormous_sizes_do_not_overflow_the_estimate() {
        assert_eq!(
            estimate_memory_fit(u64::MAX, &KNOWN, u64::MAX, u64::MAX),
            MemoryFit::Tight
        );
    }
}
