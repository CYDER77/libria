//! The context window a model is loaded with: what the server is told, so
//! that the longest window it finds room for leaves the memory LibrIA wants
//! free.

use std::num::NonZeroU32;

use libria_domain::memory_margin;

/// The bytes of a MiB, in which the server counts memory.
const MIB: u64 = 1024 * 1024;

/// How the server is told which context window to open.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Window {
    /// This many tokens, or all the model was trained on if that is less.
    Exactly(NonZeroU32),
    /// All the model was trained on, shortened to what fits.
    Fitted {
        /// The window it is never shortened under, in tokens: the server
        /// then moves layers off the graphics cards instead.
        shortest: NonZeroU32,
        /// The memory to leave free on each graphics card, in the server's
        /// order, or in the computer's memory when there is none, in MiB.
        margins_mib: Vec<u64>,
    },
}

impl Window {
    /// The fewest tokens this window has, for a model trained on as many.
    pub(crate) fn least_tokens(&self) -> u32 {
        match self {
            Self::Exactly(tokens) => tokens.get(),
            Self::Fitted { shortest, .. } => shortest.get(),
        }
    }
}

/// The memory of a graphics card the server would use.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Card {
    /// All of it, in bytes.
    pub(crate) total_bytes: u64,
    /// What is free, in bytes.
    pub(crate) free_bytes: u64,
    /// Whether it is a part of the computer's own memory, as that of most
    /// chips built into a processor; `None` when the server does not say.
    pub(crate) shares_memory: Option<bool>,
}

/// The computer's memory.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct MachineMemory {
    /// All of it, in bytes, when known.
    pub(crate) total_bytes: Option<u64>,
    /// What programs can still have of it, in bytes, when known.
    pub(crate) available_bytes: Option<u64>,
}

/// The memory to leave free on each of `cards`, or in the computer's memory
/// when there is none, in MiB: the margin of [`memory_margin`], and what the
/// server does not count.
///
/// It measures a window against what each card says is free, or without a
/// card against all the memory of the computer. Neither tells what the other
/// programs hold of a memory they share. `kept_bytes` is what the server
/// will take besides, for the conversations it sets aside.
pub(crate) fn margins_mib(cards: &[Card], memory: MachineMemory, kept_bytes: u64) -> Vec<u64> {
    let total = memory.total_bytes.unwrap_or(0);
    let available = memory.available_bytes;
    let computer_margin = memory_margin(total).saturating_add(kept_bytes);
    if cards.is_empty() {
        let taken = available.map_or(0, |available| total.saturating_sub(available));
        return vec![in_mib(computer_margin.saturating_add(taken))];
    }
    let margin_on = |card: &Card| {
        let own = memory_margin(card.total_bytes);
        let Some(available) = available.filter(|_| card.shares_memory != Some(false)) else {
            return own;
        };
        let room = available.saturating_sub(computer_margin);
        own.max(card.free_bytes.saturating_sub(room))
    };
    cards.iter().map(margin_on).map(in_mib).collect()
}

/// A memory in MiB, a part of one counted whole.
fn in_mib(bytes: u64) -> u64 {
    bytes.div_ceil(MIB)
}

#[cfg(test)]
mod tests {
    use super::*;

    const GIB: u64 = 1024 * MIB;

    fn computer(total: u64, available: u64) -> MachineMemory {
        MachineMemory {
            total_bytes: Some(total),
            available_bytes: Some(available),
        }
    }

    fn card(shares_memory: Option<bool>) -> Card {
        Card {
            total_bytes: 30 * GIB,
            free_bytes: 28 * GIB,
            shares_memory,
        }
    }

    #[test]
    fn without_a_card_what_the_other_programs_hold_is_left_too() {
        // 6 GiB of margin, 20 taken, 2 for the conversations set aside.
        assert_eq!(
            margins_mib(&[], computer(60 * GIB, 40 * GIB), 2 * GIB),
            [28 * 1024]
        );
    }

    #[test]
    fn a_card_with_its_own_memory_only_leaves_the_margin() {
        // However little the computer has.
        assert_eq!(
            margins_mib(&[card(Some(false))], computer(8 * GIB, GIB), 2 * GIB),
            [3 * 1024]
        );
    }

    #[test]
    fn a_chip_that_shares_the_memory_leaves_what_the_computer_lacks() {
        let margins = |available| {
            let memory = computer(60 * GIB, available);
            margins_mib(&[card(Some(true))], memory, 2 * GIB)
        };

        // 58 - 6 - 2 = 50 GiB for the model: more than the chip has.
        assert_eq!(margins(58 * GIB), [3 * 1024]);
        // 20 - 6 - 2 = 12 GiB, of the 28 the chip says are free.
        assert_eq!(margins(20 * GIB), [16 * 1024]);
        // Nothing for the model beside the margin.
        assert_eq!(margins(5 * GIB), [28 * 1024]);
    }

    #[test]
    fn a_card_that_does_not_say_is_taken_for_one_that_shares() {
        let memory = computer(60 * GIB, 20 * GIB);

        assert_eq!(margins_mib(&[card(None)], memory, 2 * GIB), [16 * 1024]);
    }

    #[test]
    fn each_card_has_its_margin_in_order() {
        let cards = [card(Some(true)), card(Some(false))];
        let memory = computer(60 * GIB, 20 * GIB);

        assert_eq!(margins_mib(&cards, memory, 2 * GIB), [16 * 1024, 3 * 1024]);
    }

    #[test]
    fn a_computer_that_does_not_tell_its_memory_leaves_the_plain_margin() {
        let unknown = MachineMemory::default();

        assert_eq!(margins_mib(&[], unknown, 0), [1024]);
        assert_eq!(margins_mib(&[card(Some(true))], unknown, 0), [3 * 1024]);
    }

    #[test]
    fn a_part_of_a_mib_is_left_whole() {
        assert_eq!(
            margins_mib(&[], computer(20 * GIB + 10, 20 * GIB + 10), 0),
            [2 * 1024 + 1]
        );
    }
}
