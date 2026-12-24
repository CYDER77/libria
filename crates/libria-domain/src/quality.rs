use crate::{ModelFormat, Quantization};

/// How much of a model's precision its weights keep, the coarsest first: a
/// rough level that helps the user choose among the quantizations of one
/// model, not a measure of its answers.
///
/// Read from a file's name ([`Quantization::quality`](crate::Quantization::quality))
/// until its header tells how large its weights really are
/// ([`WeightsSize::quality`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Quality {
    /// Less than 2 bits per weight: a 1-bit Qwen3.8-27B sometimes answers
    /// nothing at all.
    VeryCoarse,
    /// From 2 bits per weight to less than 2.75: its answers may be poor.
    Coarse,
    /// From 2.75 bits per weight to less than 5: what most people run. A
    /// "2-bit" Qwen3.8-27B that keeps 2.8 bits answers well.
    Balanced,
    /// From 5 bits per weight to less than 16: close to the original.
    Fine,
    /// 16 or 32 bits per weight: plain floats, as published.
    Unquantized,
}

impl Quality {
    /// The level of a model in `format`, as far as its files' names tell:
    /// what its `quantization` stands for, and plain floats for a
    /// safetensors model.
    pub(crate) fn named(format: ModelFormat, quantization: Option<&Quantization>) -> Option<Self> {
        match format {
            ModelFormat::Gguf => quantization.map(Quantization::quality),
            ModelFormat::Safetensors => Some(Self::Unquantized),
        }
    }

    /// Whether a model kept that way may answer poorly, or not at all.
    pub fn is_coarse(self) -> bool {
        matches!(self, Self::VeryCoarse | Self::Coarse)
    }
}

/// How many weights some tensors hold, and the bytes they take in their
/// file.
///
/// The fields are public because it is plain data: no rule links them.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct WeightsSize {
    /// How many numbers they hold.
    pub count: u64,
    /// The bytes these numbers take.
    pub bytes: u64,
}

impl WeightsSize {
    /// Both sizes together, as those of two parts of a split model.
    #[must_use]
    pub fn and(self, other: Self) -> Self {
        Self {
            count: self.count.saturating_add(other.count),
            bytes: self.bytes.saturating_add(other.bytes),
        }
    }

    /// The level that the bits each weight really takes amount to, or
    /// `None` without any weight.
    pub fn quality(self) -> Option<Quality> {
        // In hundredths of a bit: 8 bits a byte, 100 hundredths a bit. Wider
        // numbers, so that no size overflows.
        let hundredths = (u128::from(self.bytes) * 800).checked_div(u128::from(self.count))?;
        Some(match hundredths {
            0..200 => Quality::VeryCoarse,
            200..275 => Quality::Coarse,
            275..500 => Quality::Balanced,
            500..1_600 => Quality::Fine,
            _ => Quality::Unquantized,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Eight hundred million weights of `hundredths` of a bit each.
    fn of_bits(hundredths: u64) -> WeightsSize {
        WeightsSize {
            count: 800_000_000,
            bytes: hundredths * 1_000_000,
        }
    }

    #[test]
    fn the_level_follows_the_bits_each_weight_takes() {
        let cases = [
            // Qwen3.8-27B UD-IQ1_S.
            (171, Quality::VeryCoarse),
            (199, Quality::VeryCoarse),
            (200, Quality::Coarse),
            // Inkling-2-Mini UD-IQ1_S, a "1-bit" file.
            (231, Quality::Coarse),
            (274, Quality::Coarse),
            (275, Quality::Balanced),
            // Qwen3.8-27B UD-Q2_K_XL, a "2-bit" file.
            (284, Quality::Balanced),
            (499, Quality::Balanced),
            (500, Quality::Fine),
            (850, Quality::Fine),
            (1_599, Quality::Fine),
            (1_600, Quality::Unquantized),
            (3_200, Quality::Unquantized),
        ];

        for (bits, expected) in cases {
            assert_eq!(of_bits(bits).quality(), Some(expected), "{bits}");
        }
    }

    #[test]
    fn sizes_out_of_reach_do_not_overflow() {
        let huge = WeightsSize {
            count: u64::MAX,
            bytes: u64::MAX,
        };

        assert_eq!(huge.and(huge), huge);
        assert_eq!(huge.quality(), Some(Quality::Fine));
    }

    #[test]
    fn no_weight_has_no_level() {
        assert_eq!(WeightsSize::default().quality(), None);
    }

    #[test]
    fn the_parts_of_a_model_make_one_size() {
        // The table of embeddings published in a part of its own.
        let parts = of_bits(150).and(of_bits(450));

        assert_eq!(parts.quality(), Some(Quality::Balanced));
    }

    #[test]
    fn only_the_two_lowest_levels_are_coarse() {
        assert!(Quality::VeryCoarse.is_coarse());
        assert!(Quality::Coarse.is_coarse());
        assert!(!Quality::Balanced.is_coarse());
        assert!(!Quality::Unquantized.is_coarse());
    }
}
