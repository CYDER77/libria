use std::path::{Path, PathBuf};

/// What the name of one part of a model split into several files says, as
/// llama.cpp's `gguf-split` writes it: "Model-Q8_0-00001-of-00003.gguf".
///
/// The parts are only found by their names: the engine is given the first
/// one, and looks for the others beside it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SplitPart<'name> {
    /// The path the parts share: "Model-Q8_0".
    model: &'name str,
    number: u32,
    count: u32,
    /// What follows the part's number: "-of-00003.gguf".
    rest: &'name str,
}

impl<'name> SplitPart<'name> {
    /// The part the file at `path` is, folders included, or `None` when its
    /// name is not a part's. A folder named like a part says nothing of the
    /// files in it.
    pub fn of(path: &'name str) -> Option<Self> {
        // From the end: the count and the extension, "of", the number.
        let mut pieces = path.rsplitn(4, '-');
        let (end, of, number, model) = (
            pieces.next()?,
            pieces.next()?,
            pieces.next()?,
            pieces.next()?,
        );
        let (count, extension) = end.split_once('.')?;
        let is_part = of.eq_ignore_ascii_case("of") && extension.eq_ignore_ascii_case("gguf");
        let rest = path.get(model.len() + 1 + number.len()..)?;
        is_part.then_some(Self {
            model,
            number: part_number(number)?,
            count: part_number(count)?,
            rest,
        })
    }

    /// The path every part shares: that of this one without its number, the
    /// count and the extension.
    pub fn model(&self) -> &'name str {
        self.model
    }

    /// Which part it is, from 1: the first holds what the model says of
    /// itself.
    pub fn number(&self) -> u32 {
        self.number
    }

    /// How many parts the model is split into.
    pub fn count(&self) -> u32 {
        self.count
    }

    /// Whether `other` is a part of the same model, split the same way.
    pub fn goes_with(&self, other: &SplitPart<'_>) -> bool {
        self.model == other.model && self.count == other.count
    }

    /// The path of the part `number`, beside this one.
    pub fn path_of(&self, number: u32) -> String {
        format!("{}-{number:05}{}", self.model, self.rest)
    }
}

/// The number written as `text`, in five digits as `gguf-split` does.
fn part_number(text: &str) -> Option<u32> {
    (text.len() == 5 && text.bytes().all(|byte| byte.is_ascii_digit()))
        .then(|| text.parse().ok())
        .flatten()
}

/// The other files of the GGUF model at `path`: the parts beside it when
/// its name is that of a part, none otherwise. By their names, whether
/// they exist or not.
pub fn other_parts(path: &Path) -> impl Iterator<Item = PathBuf> {
    let name = path.file_name().and_then(|name| name.to_str());
    let part = name.and_then(SplitPart::of);
    part.into_iter().flat_map(move |part| {
        (1..=part.count())
            .filter(move |number| *number != part.number())
            .map(move |number| path.with_file_name(part.path_of(number)))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_other_parts_of_a_file_are_beside_it() {
        let others = |path: &str| other_parts(Path::new(path)).collect::<Vec<_>>();

        assert_eq!(
            others("/m-00001-of-00009/q-00001-of-00003.gguf"),
            [
                Path::new("/m-00001-of-00009/q-00002-of-00003.gguf"),
                Path::new("/m-00001-of-00009/q-00003-of-00003.gguf"),
            ]
        );
        assert_eq!(others("/models/qwen.gguf"), [] as [PathBuf; 0]);
        assert_eq!(others("/"), [] as [PathBuf; 0]);
    }

    #[test]
    fn a_part_is_told_by_its_name() {
        let part = SplitPart::of("Q8_0/Model-Q8_0-00002-of-00003.gguf").unwrap();

        assert_eq!(part.model(), "Q8_0/Model-Q8_0");
        assert_eq!(part.number(), 2);
        assert_eq!(part.count(), 3);
    }

    #[test]
    fn a_name_that_is_not_a_part_s_is_none() {
        for name in [
            "qwen2.5-0.5b-instruct-q4_k_m.gguf",
            // A folder named like a part says nothing of the file in it.
            "model-00001-of-00002/model-q4_0.gguf",
            "model-of-00002.gguf",
            "model-00001-of-.gguf",
            "model-1-of-2.gguf",
            "model-00001-of-00002.safetensors",
            "model-00001-of-00002",
            "",
        ] {
            assert_eq!(SplitPart::of(name), None, "{name}");
        }
    }

    #[test]
    fn the_other_parts_are_named_as_this_one_is() {
        let part = SplitPart::of("Q8_0/Model-00001-OF-00012.GGUF").unwrap();

        assert_eq!(part.path_of(1), "Q8_0/Model-00001-OF-00012.GGUF");
        assert_eq!(part.path_of(12), "Q8_0/Model-00012-OF-00012.GGUF");
    }

    #[test]
    fn parts_go_together_when_their_model_and_their_count_are_the_same() {
        let part = |name| SplitPart::of(name).unwrap();
        let first = part("Q8_0/Model-00001-of-00002.gguf");

        assert!(first.goes_with(&part("Q8_0/Model-00002-of-00002.gguf")));
        assert!(!first.goes_with(&part("Q8_0/Model-00002-of-00003.gguf")));
        assert!(!first.goes_with(&part("BF16/Model-00002-of-00002.gguf")));
    }
}
