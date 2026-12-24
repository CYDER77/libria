use libria_domain::{MemoryFit, ModelFormat, Verdict};

use super::list_model_files::FileChoice;

/// Which model of a repository LibrIA suggests, for the memory there is to
/// spare.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Suggestion {
    /// The one whose main file has this name (see
    /// [`ModelPackage::name`](libria_domain::ModelPackage::name)).
    Model(String),
    /// None: those that may run would all take some of the memory kept for
    /// the other programs, or do not fit.
    NoneFits {
        /// The memory to have free for the smallest of them to fit.
        wanted_bytes: u64,
    },
    /// Nothing can be said: the memory to spare is not known, or LibrIA
    /// runs none of them, as far as it knows.
    NotKnown,
}

impl Suggestion {
    /// The suggestion among `files`, the models of one repository, when
    /// `margin_bytes` are to be left to the other programs.
    ///
    /// It is the finest that fits with a useful context window
    /// ([`MemoryFit::Fits`]), by its quality
    /// ([`ModelPackage::quality`](libria_domain::ModelPackage::quality)),
    /// then by its size, among those LibrIA knows it can run. A GGUF model
    /// comes before a safetensors one, which runs several times slower.
    pub(crate) fn among(files: &[FileChoice], margin_bytes: u64) -> Self {
        let fits = |choice: &FileChoice| choice.memory_fit == Some(MemoryFit::Fits);
        let finest = files
            .iter()
            .filter(|choice| fits(choice) && is_known_to_run(&choice.verdict))
            .max_by_key(|choice| {
                let package = &choice.package;
                let is_gguf = package.format() == ModelFormat::Gguf;
                (is_gguf, package.quality(), package.size_bytes())
            });
        if let Some(finest) = finest {
            return Self::Model(finest.package.name().to_owned());
        }

        let may_run: Vec<&FileChoice> = files
            .iter()
            .filter(|choice| !matches!(choice.verdict, Verdict::Unusable(_)))
            .collect();
        let none_fits = may_run
            .iter()
            .all(|choice| choice.memory_fit.is_some() && !fits(choice));
        may_run
            .iter()
            .map(|choice| choice.memory_needed)
            .min()
            .filter(|_| none_fits)
            .map_or(Self::NotKnown, |needed| Self::NoneFits {
                wanted_bytes: needed.saturating_add(margin_bytes),
            })
    }
}

/// Whether nothing is left to find out to say that LibrIA runs the model.
fn is_known_to_run(verdict: &Verdict) -> bool {
    matches!(verdict, Verdict::Usable | Verdict::UsableWithWarnings(_))
}

#[cfg(test)]
mod tests {
    use libria_domain::{MissingFact, ModelFile, ModelPackage, Reason, Sha256, Warning};

    use super::*;

    const GIB: u64 = 1024 * 1024 * 1024;

    /// The model of the file `name`, which LibrIA runs and which needs
    /// `needed` GiB of memory.
    fn choice(name: &str, needed: u64, fit: MemoryFit) -> FileChoice {
        let format = if name.ends_with(".safetensors") {
            ModelFormat::Safetensors
        } else {
            ModelFormat::Gguf
        };
        let sha256 = Sha256::from_hex(&"ab".repeat(32)).unwrap();
        let file = ModelFile::new(name, (needed - 1) * GIB, sha256).unwrap();
        FileChoice {
            package: ModelPackage::new(format, vec![file]).unwrap(),
            verdict: Verdict::Usable,
            memory_fit: Some(fit),
            memory_needed: needed * GIB,
            partial_bytes: 0,
        }
    }

    fn suggested(files: &[FileChoice]) -> Suggestion {
        Suggestion::among(files, 6 * GIB)
    }

    fn model(name: &str) -> Suggestion {
        Suggestion::Model(name.to_owned())
    }

    #[test]
    fn the_finest_that_fits_is_suggested() {
        let files = [
            choice("m-Q2_K.gguf", 4, MemoryFit::Fits),
            choice("m-Q4_K_M.gguf", 6, MemoryFit::Fits),
            choice("m-Q5_K_M.gguf", 7, MemoryFit::Fits),
            choice("m-Q6_K.gguf", 8, MemoryFit::Fits),
            choice("m-Q8_0.gguf", 9, MemoryFit::Tight),
            choice("m-BF16.gguf", 17, MemoryFit::TooLarge),
        ];

        // Q5 and Q6 are of one level: the largest keeps the most.
        assert_eq!(suggested(&files), model("m-Q6_K.gguf"));
    }

    #[test]
    fn the_level_of_quality_counts_before_the_size() {
        let files = [
            choice("small-1b-Q8_0.gguf", 3, MemoryFit::Fits),
            choice("large-9b-Q2_K.gguf", 5, MemoryFit::Fits),
            choice("no-label.gguf", 6, MemoryFit::Fits),
        ];

        assert_eq!(suggested(&files), model("small-1b-Q8_0.gguf"));
    }

    #[test]
    fn a_safetensors_model_is_suggested_only_when_no_gguf_one_fits() {
        let safetensors = choice("model.safetensors", 9, MemoryFit::Fits);
        let gguf = choice("m-Q4_K_M.gguf", 4, MemoryFit::Fits);
        let tight = choice("m-Q4_K_M.gguf", 4, MemoryFit::Tight);

        assert_eq!(
            suggested(&[gguf, safetensors.clone()]),
            model("m-Q4_K_M.gguf")
        );
        assert_eq!(suggested(&[tight, safetensors]), model("model.safetensors"));
    }

    #[test]
    fn a_model_libria_cannot_run_or_has_not_judged_is_not_suggested() {
        let mut refused = choice("m-Q6_K.gguf", 8, MemoryFit::Fits);
        refused.verdict = Verdict::Unusable(Reason::NoChatTemplate);
        let mut unjudged = choice("m-Q5_K_M.gguf", 7, MemoryFit::Fits);
        unjudged.verdict = Verdict::NotJudged(vec![MissingFact::ChatTemplate]);
        let mut warned = choice("m-Q4_K_M.gguf", 6, MemoryFit::Fits);
        warned.verdict = Verdict::UsableWithWarnings(vec![Warning::ReasoningModel]);

        assert_eq!(
            suggested(&[warned, unjudged.clone(), refused.clone()]),
            model("m-Q4_K_M.gguf")
        );
        // The one not judged fits: it would be wrong to say that none does.
        assert_eq!(suggested(&[unjudged, refused]), Suggestion::NotKnown);
    }

    #[test]
    fn when_none_fits_the_memory_the_smallest_would_want_is_told() {
        let mut refused = choice("m-Q1_0.gguf", 2, MemoryFit::Fits);
        refused.verdict = Verdict::Unusable(Reason::NoChatTemplate);
        let files = [
            refused,
            choice("m-Q2_K.gguf", 4, MemoryFit::Tight),
            choice("m-Q4_K_M.gguf", 6, MemoryFit::TooLarge),
        ];

        // With what is left to the other programs.
        assert_eq!(
            suggested(&files),
            Suggestion::NoneFits {
                wanted_bytes: 10 * GIB
            }
        );
    }

    #[test]
    fn nothing_is_said_without_the_memory_or_without_a_model_to_run() {
        let mut unknown = choice("m-Q2_K.gguf", 4, MemoryFit::Fits);
        unknown.memory_fit = None;
        let mut refused = choice("m-Q4_K_M.gguf", 90, MemoryFit::TooLarge);
        refused.verdict = Verdict::Unusable(Reason::TooLarge(None));

        assert_eq!(suggested(&[unknown]), Suggestion::NotKnown);
        assert_eq!(suggested(&[refused]), Suggestion::NotKnown);
        assert_eq!(suggested(&[]), Suggestion::NotKnown);
    }
}
