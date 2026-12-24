use crate::{AccessRefusal, Candidate, MemoryShortage};

/// Whether LibrIA can run a model, as [`judge`](crate::judge) decides it
/// from what is known of the model and of the engine of its format.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verdict {
    /// The model should load and chat.
    Usable,
    /// The model should load and chat, but the user should know these
    /// first, in the order checked. Never empty when `judge` gives it.
    UsableWithWarnings(Vec<Warning>),
    /// The model cannot be run, for this reason: the first one checked
    /// that the facts prove.
    Unusable(Reason),
    /// Nothing proves the model unusable, but some fact needed to say it
    /// is usable is not known. Never empty when `judge` gives it.
    NotJudged(Vec<MissingFact>),
}

/// Why a model cannot be run. `judge` checks them in the order below:
/// what the files are, what the engine knows, then access to the files,
/// then the machine. So a reason late in the list is the only one left:
/// a model too large is one LibrIA would run on a larger machine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reason {
    /// The file goes with a model and cannot chat alone: a vision
    /// projector, a multi-token prediction head, an importance matrix.
    CompanionFile,
    /// Part of the model is missing: a file the engine of safetensors
    /// models reads or a part of a split GGUF model, named here when it is
    /// known, or some layers of a GGUF file.
    MissingFiles(Option<String>),
    /// The file is damaged: it was cut short, by an interrupted copy for
    /// example, or its header makes no sense.
    DamagedFile,
    /// The engine knows the architecture, named here, as no chat model's:
    /// an embedding model, an image encoder, a voice... Or the file names
    /// none, as those of image and video generators.
    NotChatModel(String),
    /// The engine does not know the architecture named here.
    UnknownArchitecture(String),
    /// The safetensors weights are compressed by the method named here
    /// (`fp8`, `gptq`, `awq`, `bitsandbytes`...), which the engine does
    /// not read.
    UnsupportedQuantization(String),
    /// The weights hold numbers of the type named here, which the engine
    /// does not know. A GGUF file gives no name, only a number.
    UnknownTensorType(String),
    /// The model has no chat template, so it cannot be given a
    /// conversation: often a base model, trained to continue a text.
    NoChatTemplate,
    /// The engine cannot apply the model's chat template.
    UnsupportedChatTemplate,
    /// The repository is gated, and the catalogue does not let the user
    /// download its files, for the reason given here.
    AccessRefused(AccessRefusal),
    /// The machine has too little memory for the model, by these sizes when
    /// they are known: the engine may say so without giving any.
    TooLarge(Option<MemoryShortage>),
}

impl Reason {
    /// Where it comes in the order of the checks, from 1: a later one is
    /// closer to a usable model.
    fn step(&self) -> u8 {
        match self {
            Self::CompanionFile => 1,
            Self::MissingFiles(_) => 2,
            Self::DamagedFile => 3,
            Self::NotChatModel(_) => 4,
            Self::UnknownArchitecture(_) => 5,
            Self::UnsupportedQuantization(_) => 6,
            Self::UnknownTensorType(_) => 7,
            Self::NoChatTemplate => 8,
            Self::UnsupportedChatTemplate => 9,
            Self::AccessRefused(_) => 10,
            Self::TooLarge(_) => 11,
        }
    }
}

/// What the user should know before running a usable model.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Warning {
    /// The weights keep less than two bits each
    /// ([`Quality::VeryCoarse`](crate::Quality::VeryCoarse)): the model may
    /// answer nothing that makes sense, or nothing at all.
    VeryCoarseQuantization,
    /// The weights keep little more than two bits each
    /// ([`Quality::Coarse`](crate::Quality::Coarse)): the model may answer
    /// poorly.
    CoarseQuantization,
    /// The model reasons before it answers, which LibrIA shows as part of
    /// the answer for now, and which takes time and room in the
    /// conversation.
    ReasoningModel,
    /// The weights leave little room in the memory to spare now, or do not
    /// fit in it: the model may be slow, fail on a long conversation, or not
    /// load until other programs are closed.
    TightMemory,
}

/// A fact a verdict needs that is not known.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MissingFact {
    /// The files its repository holds.
    Files,
    /// The model's architecture.
    Architecture,
    /// The types of numbers a GGUF file's weights hold, which its name does
    /// not tell either.
    TensorTypes,
    /// Whether the model has a chat template, and which.
    ChatTemplate,
    /// Whether the catalogue lets the user's account download the files of
    /// a gated repository.
    Access,
}

/// A candidate and its verdict.
///
/// The fields are public because it is plain data: the verdict is the one
/// `judge` gave the candidate.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Judgement {
    /// The model judged.
    pub candidate: Candidate,
    /// What was decided.
    pub verdict: Verdict,
}

impl Judgement {
    /// The judgement that brings the user closest to chatting, among those
    /// of one repository's candidates, or `None` when there are none: a
    /// usable model first, then one with the fewest warnings, then one not
    /// judged, then an unusable one whose reason comes last in the order of
    /// the checks. Between equals, the largest usable or unjudged model,
    /// the finest; the smallest unusable one, the closest to fitting; then
    /// the first listed.
    pub fn best(judgements: &[Judgement]) -> Option<&Judgement> {
        // `max_by_key` keeps the last of equals: going backwards, that is
        // the first listed.
        judgements
            .iter()
            .rev()
            .max_by_key(|judgement| judgement.standing())
    }

    /// How close the judgement brings the user to chatting, the higher the
    /// closer: its verdict's tier, its rank within the tier, then its size,
    /// counted against an unusable model.
    fn standing(&self) -> (u8, i64, i128) {
        let size = i128::from(self.candidate.weights_bytes());
        let count = |items: usize| i64::try_from(items).unwrap_or(i64::MAX);
        match &self.verdict {
            Verdict::Usable => (3, 0, size),
            Verdict::UsableWithWarnings(warnings) => (3, -count(warnings.len()), size),
            Verdict::NotJudged(missing) => (2, -count(missing.len()), size),
            Verdict::Unusable(reason) => (1, i64::from(reason.step()), -size),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ModelFile, ModelFormat, ModelPackage, Sha256};

    const GIB: u64 = 1024 * 1024 * 1024;

    fn judged(name: &str, size_bytes: u64, verdict: Verdict) -> Judgement {
        let file = ModelFile::new(
            name,
            size_bytes,
            Sha256::from_hex(&"ab".repeat(32)).unwrap(),
        )
        .unwrap();
        let package = ModelPackage::new(ModelFormat::Gguf, vec![file]).unwrap();
        Judgement {
            candidate: Candidate::of_package(&package),
            verdict,
        }
    }

    fn best_name(judgements: &[Judgement]) -> Option<&str> {
        Judgement::best(judgements).map(|best| best.candidate.name())
    }

    #[test]
    fn a_usable_model_beats_one_with_warnings_which_beats_one_not_judged() {
        let judgements = [
            judged(
                "not-judged.gguf",
                GIB,
                Verdict::NotJudged(vec![MissingFact::Architecture]),
            ),
            judged(
                "warned.gguf",
                GIB,
                Verdict::UsableWithWarnings(vec![Warning::ReasoningModel]),
            ),
            judged("usable.gguf", GIB, Verdict::Usable),
            judged(
                "unusable.gguf",
                GIB,
                Verdict::Unusable(Reason::TooLarge(None)),
            ),
        ];

        assert_eq!(best_name(&judgements), Some("usable.gguf"));
        assert_eq!(best_name(&judgements[..2]), Some("warned.gguf"));
        assert_eq!(
            best_name(&[judgements[3].clone(), judgements[0].clone()]),
            Some("not-judged.gguf")
        );
    }

    #[test]
    fn fewer_warnings_beat_more() {
        let judgements = [
            judged(
                "two.gguf",
                GIB,
                Verdict::UsableWithWarnings(vec![
                    Warning::CoarseQuantization,
                    Warning::ReasoningModel,
                ]),
            ),
            judged(
                "one.gguf",
                GIB,
                Verdict::UsableWithWarnings(vec![Warning::ReasoningModel]),
            ),
        ];

        assert_eq!(best_name(&judgements), Some("one.gguf"));
    }

    #[test]
    fn among_unusable_models_the_reason_checked_last_wins() {
        let judgements = [
            judged(
                "mmproj-F16.gguf",
                GIB,
                Verdict::Unusable(Reason::CompanionFile),
            ),
            judged(
                "model-Q8_0.gguf",
                9 * GIB,
                Verdict::Unusable(Reason::TooLarge(None)),
            ),
            judged(
                "head.gguf",
                GIB,
                Verdict::Unusable(Reason::MissingFiles(None)),
            ),
        ];

        assert_eq!(best_name(&judgements), Some("model-Q8_0.gguf"));
    }

    #[test]
    fn among_equals_the_finest_usable_model_and_the_smallest_unusable_one_win() {
        let usable = [
            judged("model-Q4_K_M.gguf", 4 * GIB, Verdict::Usable),
            judged("model-Q8_0.gguf", 8 * GIB, Verdict::Usable),
        ];
        let too_large = [
            judged(
                "model-Q8_0.gguf",
                80 * GIB,
                Verdict::Unusable(Reason::TooLarge(None)),
            ),
            judged(
                "model-Q4_K_M.gguf",
                40 * GIB,
                Verdict::Unusable(Reason::TooLarge(None)),
            ),
        ];

        assert_eq!(best_name(&usable), Some("model-Q8_0.gguf"));
        assert_eq!(best_name(&too_large), Some("model-Q4_K_M.gguf"));
    }

    #[test]
    fn among_true_equals_the_first_listed_wins() {
        let judgements = [
            judged("first.gguf", GIB, Verdict::Usable),
            judged("second.gguf", GIB, Verdict::Usable),
        ];

        assert_eq!(best_name(&judgements), Some("first.gguf"));
    }

    #[test]
    fn no_candidate_has_no_best_judgement() {
        assert_eq!(Judgement::best(&[]), None);
    }

    #[test]
    fn the_reasons_come_in_the_order_of_the_checks() {
        let reasons = [
            Reason::CompanionFile,
            Reason::MissingFiles(None),
            Reason::DamagedFile,
            Reason::NotChatModel("bert".to_owned()),
            Reason::UnknownArchitecture("lfm3".to_owned()),
            Reason::UnsupportedQuantization("fp8".to_owned()),
            Reason::UnknownTensorType("F8_E5M2".to_owned()),
            Reason::NoChatTemplate,
            Reason::UnsupportedChatTemplate,
            Reason::AccessRefused(AccessRefusal::NoToken),
            Reason::TooLarge(None),
        ];

        let steps: Vec<u8> = reasons.iter().map(Reason::step).collect();
        assert_eq!(steps, (1..=11).collect::<Vec<u8>>());
    }
}
