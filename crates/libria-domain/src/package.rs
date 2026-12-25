use std::path::{Component, Path};

use crate::{DomainError, ModelFile, ModelFormat, Quality, Quantization, RemoteFile, RepositoryId};

/// The files that make up one model of a catalogue repository: one GGUF
/// file, every part of a GGUF model split into several, or the files of a
/// safetensors model (its configuration, its tokenizer and its weights).
/// They are downloaded together, and the model enters the library only once
/// every one of them is there.
///
/// The first file is the package's main file, which names it: the GGUF
/// file itself, the first part of a split model, by which the engine loads
/// it, or the safetensors weights (`model.safetensors`, or the index of
/// their parts).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelPackage {
    format: ModelFormat,
    files: Vec<ModelFile>,
}

/// The safetensors weights in one file.
const WEIGHTS: &str = "model.safetensors";
/// The list of the parts the safetensors weights are spread over.
const WEIGHTS_INDEX: &str = "model.safetensors.index.json";
/// The files every safetensors model needs besides its weights: its
/// configuration and its tokenizer, as the safetensors engine reads them.
const REQUIRED: [&str; 3] = ["config.json", "tokenizer.json", "tokenizer_config.json"];
/// The files a safetensors model may have that the engine reads when they
/// are there: more tokens that end a reply, and a chat template of its own.
const OPTIONAL: [&str; 2] = ["generation_config.json", "chat_template.jinja"];

impl ModelPackage {
    /// A package of `format` made of `files`, the main one first, as it was
    /// listed before. Returns [`DomainError::InvalidPackage`] when there is
    /// no file, when a GGUF package is neither one file nor every part of one
    /// split model in order, or when a file of a safetensors package is not
    /// a plain name: its files sit side by side in one folder, and a name
    /// with a folder in it could lead out of it.
    pub fn new(format: ModelFormat, files: Vec<ModelFile>) -> Result<Self, DomainError> {
        let valid = match format {
            ModelFormat::Gguf => is_whole_gguf(files.iter()),
            ModelFormat::Safetensors => {
                !files.is_empty() && files.iter().all(|file| is_plain_name(file.name()))
            }
        };
        if !valid {
            return Err(DomainError::InvalidPackage);
        }
        Ok(Self { format, files })
    }

    /// The models a repository holding `files` offers, GGUF ones first in
    /// the order listed, then its safetensors model if it has one:
    ///
    /// - each GGUF file, the parts of a split model making one, when none
    ///   is missing; but not the files that go with a model and cannot chat
    ///   alone (see [`ModelFile::is_companion_among`]);
    /// - the safetensors model at the repository's root, when it has every
    ///   file the engine reads: `config.json`, `tokenizer.json`,
    ///   `tokenizer_config.json`, and its weights, `model.safetensors` (taken
    ///   first when both are there) or `model.safetensors.index.json` and
    ///   every part `model-NNNNN-of-MMMMM.safetensors`, in any number of
    ///   digits; with
    ///   `generation_config.json` and `chat_template.jinja` when there.
    ///   Other files are left out: other formats of the weights (`.bin`,
    ///   ONNX, `consolidated.safetensors`), the folders, the README.
    pub fn in_repository(files: &[ModelFile]) -> Vec<Self> {
        let gguf = gguf_models(files)
            .into_iter()
            .filter(|parts| is_whole_gguf(parts.iter().copied()))
            .filter(|parts| !parts.iter().any(|part| part.is_companion_among(files)))
            .map(|parts| Self {
                format: ModelFormat::Gguf,
                files: parts.into_iter().cloned().collect(),
            });
        gguf.chain(safetensors_model(files)).collect()
    }

    /// Its format, which decides the engine that loads it.
    pub fn format(&self) -> ModelFormat {
        self.format
    }

    /// The file that names it: the GGUF file, the first part of a split
    /// model, or the safetensors weights.
    pub fn main_file(&self) -> &ModelFile {
        // `new` and `in_repository` never make a package without files.
        &self.files[0]
    }

    /// Its name: the path of its main file in the repository.
    pub fn name(&self) -> &str {
        self.main_file().name()
    }

    /// Every file it is made of, the main one first.
    pub fn files(&self) -> &[ModelFile] {
        &self.files
    }

    /// Whether it is a GGUF model split into several files, each of which
    /// starts with a header of its own.
    pub fn is_split(&self) -> bool {
        self.format == ModelFormat::Gguf && self.files.len() > 1
    }

    /// The size of all its files together, in bytes.
    pub fn size_bytes(&self) -> u64 {
        self.files.iter().map(ModelFile::size_bytes).sum()
    }

    /// The size of its weights, in bytes, as stored: the GGUF file, all the
    /// parts of a split one, or the `*.safetensors` files. What the model
    /// takes in memory depends on it.
    pub fn weights_bytes(&self) -> u64 {
        match self.format {
            ModelFormat::Gguf => self.size_bytes(),
            ModelFormat::Safetensors => self
                .files
                .iter()
                .filter(|file| file.name().ends_with(".safetensors"))
                .map(ModelFile::size_bytes)
                .sum(),
        }
    }

    /// The quantization its GGUF file's name says, if any. A safetensors
    /// model has none.
    pub fn quantization(&self) -> Option<&Quantization> {
        match self.format {
            ModelFormat::Gguf => self.main_file().quantization(),
            ModelFormat::Safetensors => None,
        }
    }

    /// How much of the model's precision its weights keep, as far as the
    /// files' names tell: what a GGUF file's quantization stands for, and
    /// plain floats for a safetensors model.
    pub fn quality(&self) -> Option<Quality> {
        Quality::named(self.format, self.quantization())
    }
}

/// A model package and the repository it belongs to: what to download,
/// and from where.
///
/// The fields are public because it is plain data: each one checks its
/// own rules.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemotePackage {
    /// The repository the package belongs to.
    pub repository: RepositoryId,
    /// The package.
    pub package: ModelPackage,
}

impl RemotePackage {
    /// Each of its files, with its repository, the main one first.
    pub fn files(&self) -> impl Iterator<Item = RemoteFile> + '_ {
        self.package.files().iter().map(|file| RemoteFile {
            repository: self.repository.clone(),
            file: file.clone(),
        })
    }
}

/// The GGUF files among `files`, as the models they make, in the order
/// listed: each file alone, but the parts of a split model together, by
/// their numbers, where the first of them is listed. Some may be missing
/// (see [`is_whole_gguf`]).
pub(crate) fn gguf_models(files: &[ModelFile]) -> Vec<Vec<&ModelFile>> {
    let mut models: Vec<Vec<&ModelFile>> = Vec::new();
    for file in files.iter().filter(|file| is_gguf(file.name())) {
        let begun = file.split_part().and_then(|part| {
            models.iter_mut().find(|parts| {
                let first = parts.first().and_then(|first| first.split_part());
                first.is_some_and(|first| first.goes_with(&part))
            })
        });
        match begun {
            Some(parts) => parts.push(file),
            None => models.push(vec![file]),
        }
    }
    for parts in &mut models {
        parts.sort_by_key(|file| file.split_part().map(|part| part.number()));
    }
    models
}

/// Whether `files` are all it takes to load one GGUF model: a file that is
/// no part of another, or every part of a split model, in order.
pub(crate) fn is_whole_gguf<'a>(files: impl ExactSizeIterator<Item = &'a ModelFile>) -> bool {
    let found = files.len();
    let mut files = files.peekable();
    let Some(first) = files.peek() else {
        return false;
    };
    let Some(first) = first.split_part() else {
        return found == 1;
    };
    usize::try_from(first.count()) == Ok(found)
        && files.zip(1..).all(|(file, number)| {
            file.split_part()
                .is_some_and(|part| part.goes_with(&first) && part.number() == number)
        })
}

/// The safetensors model at the root of a repository holding `files`, if
/// it has every file the engine reads.
fn safetensors_model(files: &[ModelFile]) -> Option<ModelPackage> {
    let find = |name: &str| files.iter().find(|file| file.name() == name);
    let (main, parts) = match find(WEIGHTS) {
        Some(weights) => (weights, Vec::new()),
        None => (find(WEIGHTS_INDEX)?, weight_parts(files)?),
    };
    let mut package = vec![main.clone()];
    for name in REQUIRED {
        package.push(find(name)?.clone());
    }
    package.extend(OPTIONAL.into_iter().filter_map(find).cloned());
    package.extend(parts);
    Some(ModelPackage {
        format: ModelFormat::Safetensors,
        files: package,
    })
}

/// The first file that keeps `files` from holding a safetensors model at
/// their root, in the order the engine checks them; `None` when only a part
/// of the weights can be missing, or is named in a way LibrIA does not know.
pub(crate) fn missing_safetensors_file(files: &[ModelFile]) -> Option<&'static str> {
    let holds = |name: &str| files.iter().any(|file| file.name() == name);
    let required = REQUIRED.into_iter().find(|name| !holds(name));
    required.or_else(|| (!holds(WEIGHTS) && !holds(WEIGHTS_INDEX)).then_some(WEIGHTS))
}

/// The parts of the weights at the root of the repository, in order, when
/// they all agree on their count and none is missing.
fn weight_parts(files: &[ModelFile]) -> Option<Vec<ModelFile>> {
    let mut parts: Vec<(u32, u32, &ModelFile)> = files
        .iter()
        .filter_map(|file| {
            let (number, count) = part_numbers(file.name())?;
            Some((number, count, file))
        })
        .collect();
    parts.sort_by_key(|(number, _, _)| *number);
    let (first, count, _) = *parts.first()?;
    let in_a_row = parts
        .iter()
        .zip(first..)
        .all(|((number, of, _), expected)| *number == expected && *of == count);
    let complete = in_a_row && is_whole_count(first, count, u32::try_from(parts.len()).ok()?);
    complete.then(|| parts.into_iter().map(|(_, _, file)| file.clone()).collect())
}

/// Whether `found` parts numbered in a row from `first` are all those of
/// weights said to be in `count`. Some publishers number them from 0, and
/// then write at the end either how many there are or the last number.
fn is_whole_count(first: u32, count: u32, found: u32) -> bool {
    match first {
        0 => found == count || found.checked_sub(1) == Some(count),
        1 => found == count,
        _ => false,
    }
}

/// The part number and the part count of a weights part named
/// `model-NNNNN-of-MMMMM.safetensors`, as transformers names them. It writes
/// five digits, but other tools write more or fewer.
fn part_numbers(name: &str) -> Option<(u32, u32)> {
    let numbers = name.strip_prefix("model-")?.strip_suffix(".safetensors")?;
    let (number, count) = numbers.split_once("-of-")?;
    let digits = |text: &str| {
        text.bytes()
            .all(|byte| byte.is_ascii_digit())
            .then(|| text.parse().ok())
            .flatten()
    };
    Some((digits(number)?, digits(count)?))
}

/// Whether `path` names a GGUF file, by its extension, in any case.
pub(crate) fn is_gguf(path: &str) -> bool {
    path.rsplit_once('.')
        .is_some_and(|(_, extension)| extension.eq_ignore_ascii_case("gguf"))
}

/// Whether `name` is the name of a file, with no folder in it on any
/// system: no `/` nor `\`, and not `.` or `..`.
fn is_plain_name(name: &str) -> bool {
    !name.contains(['/', '\\'])
        && matches!(
            Path::new(name).components().next(),
            Some(Component::Normal(_))
        )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{GitBlobSha1, Sha256};

    const GIB: u64 = 1024 * 1024 * 1024;

    /// A file kept with Git LFS, checked by its SHA-256.
    fn lfs(name: &str, size_bytes: u64) -> ModelFile {
        ModelFile::new(
            name,
            size_bytes,
            Sha256::from_hex(&"ab".repeat(32)).unwrap(),
        )
        .unwrap()
    }

    /// A small file kept in Git, checked by its Git blob id.
    fn git(name: &str, size_bytes: u64) -> ModelFile {
        ModelFile::new(
            name,
            size_bytes,
            GitBlobSha1::from_hex(&"cd".repeat(20)).unwrap(),
        )
        .unwrap()
    }

    /// The files of Qwen/Qwen2.5-0.5B-Instruct, as the hub lists them.
    fn qwen_small() -> Vec<ModelFile> {
        vec![
            git(".gitattributes", 1_519),
            git("LICENSE", 11_343),
            git("README.md", 4_917),
            git("config.json", 659),
            git("generation_config.json", 242),
            git("merges.txt", 1_671_839),
            lfs("model.safetensors", 988_097_824),
            git("tokenizer.json", 7_031_645),
            git("tokenizer_config.json", 7_305),
            git("vocab.json", 2_776_833),
        ]
    }

    /// The files of Qwen/Qwen2.5-7B-Instruct, whose weights are in four
    /// parts.
    fn qwen_split() -> Vec<ModelFile> {
        vec![
            git("config.json", 663),
            git("generation_config.json", 243),
            lfs("model-00001-of-00004.safetensors", 3_945_441_440),
            lfs("model-00002-of-00004.safetensors", 3_864_726_352),
            lfs("model-00003-of-00004.safetensors", 3_864_726_424),
            lfs("model-00004-of-00004.safetensors", 3_556_377_672),
            git("model.safetensors.index.json", 27_752),
            git("tokenizer.json", 7_031_645),
            git("tokenizer_config.json", 7_305),
        ]
    }

    fn names(package: &ModelPackage) -> Vec<&str> {
        package.files().iter().map(ModelFile::name).collect()
    }

    fn without(files: Vec<ModelFile>, name: &str) -> Vec<ModelFile> {
        files
            .into_iter()
            .filter(|file| file.name() != name)
            .collect()
    }

    #[test]
    fn each_gguf_file_is_a_model_of_its_own() {
        let files = [
            lfs("qwen2.5-7b-instruct-q4_k_m.gguf", 4 * GIB),
            lfs("Q8_0/qwen2.5-7b-instruct-q8_0.GGUF", 8 * GIB),
            git("README.md", 4_000),
        ];

        let packages = ModelPackage::in_repository(&files);

        assert_eq!(packages.len(), 2);
        let first = &packages[0];
        assert_eq!(first.format(), ModelFormat::Gguf);
        assert_eq!(first.name(), "qwen2.5-7b-instruct-q4_k_m.gguf");
        assert_eq!(first.files(), &files[..1]);
        assert_eq!(first.size_bytes(), 4 * GIB);
        assert_eq!(first.weights_bytes(), 4 * GIB);
        assert_eq!(
            first.quantization().map(Quantization::label),
            Some("Q4_K_M")
        );
        assert_eq!(packages[1].name(), "Q8_0/qwen2.5-7b-instruct-q8_0.GGUF");
    }

    #[test]
    fn the_prediction_heads_of_a_model_are_no_model() {
        let files = [
            lfs("Qwen3.8-Flash-Next-Q4_K_M.gguf", 40 * GIB),
            lfs("MTP/mtp-Qwen3.8-Flash-Next-Q4_K_M.gguf", 3 * GIB),
        ];

        let packages = ModelPackage::in_repository(&files);

        let found: Vec<&str> = packages.iter().map(ModelPackage::name).collect();
        assert_eq!(found, ["Qwen3.8-Flash-Next-Q4_K_M.gguf"]);
    }

    /// The parts of one quantization of Qwen3.8-Flash-Next, whose first
    /// holds the header only, listed out of order.
    fn split_gguf() -> Vec<ModelFile> {
        vec![
            lfs(
                "UD-IQ1_S/Qwen3.8-Flash-Next-UD-IQ1_S-00002-of-00003.gguf",
                35 * GIB,
            ),
            lfs(
                "UD-IQ1_S/Qwen3.8-Flash-Next-UD-IQ1_S-00001-of-00003.gguf",
                10_946_618,
            ),
            lfs(
                "UD-IQ1_S/Qwen3.8-Flash-Next-UD-IQ1_S-00003-of-00003.gguf",
                27 * GIB,
            ),
        ]
    }

    #[test]
    fn a_split_gguf_model_is_one_model_named_after_its_first_part() {
        let mut files = split_gguf();
        files.insert(0, lfs("Qwen3.8-Flash-Next-Q4_0.gguf", 90 * GIB));
        files.push(lfs("mmproj-F16.gguf", GIB));

        let packages = ModelPackage::in_repository(&files);

        assert_eq!(packages.len(), 2);
        assert_eq!(packages[0].name(), "Qwen3.8-Flash-Next-Q4_0.gguf");
        let split = &packages[1];
        assert_eq!(split.format(), ModelFormat::Gguf);
        assert_eq!(
            names(split),
            [
                "UD-IQ1_S/Qwen3.8-Flash-Next-UD-IQ1_S-00001-of-00003.gguf",
                "UD-IQ1_S/Qwen3.8-Flash-Next-UD-IQ1_S-00002-of-00003.gguf",
                "UD-IQ1_S/Qwen3.8-Flash-Next-UD-IQ1_S-00003-of-00003.gguf",
            ]
        );
        assert_eq!(split.name(), split.files()[0].name());
        assert!(split.is_split());
        assert!(!packages[0].is_split());
        assert_eq!(split.weights_bytes(), 62 * GIB + 10_946_618);
        assert_eq!(split.size_bytes(), split.weights_bytes());
        assert_eq!(split.quantization().map(Quantization::label), Some("IQ1_S"));
    }

    #[test]
    fn a_split_gguf_model_missing_a_part_is_not_offered() {
        for missing in split_gguf() {
            let files = without(split_gguf(), missing.name());

            assert_eq!(ModelPackage::in_repository(&files), [], "{missing:?}");
        }
    }

    #[test]
    fn a_model_split_again_into_more_parts_is_not_mixed_with_the_parts_before() {
        // The publisher left the first way beside the second.
        let files = [
            lfs("m-Q8_0-00001-of-00002.gguf", 20),
            lfs("m-Q8_0-00001-of-00003.gguf", 10),
            lfs("m-Q8_0-00002-of-00002.gguf", 20),
            lfs("m-Q8_0-00002-of-00003.gguf", 10),
        ];

        let packages = ModelPackage::in_repository(&files);

        assert_eq!(packages.len(), 1, "{packages:?}");
        assert_eq!(packages[0].size_bytes(), 40);
    }

    #[test]
    fn a_safetensors_model_takes_the_files_the_engine_reads_and_no_other() {
        let packages = ModelPackage::in_repository(&qwen_small());

        assert_eq!(packages.len(), 1);
        let package = &packages[0];
        assert_eq!(package.format(), ModelFormat::Safetensors);
        assert_eq!(package.name(), "model.safetensors");
        assert_eq!(
            names(package),
            [
                "model.safetensors",
                "config.json",
                "tokenizer.json",
                "tokenizer_config.json",
                "generation_config.json",
            ]
        );
        assert_eq!(
            package.size_bytes(),
            988_097_824 + 659 + 7_031_645 + 7_305 + 242
        );
        assert_eq!(package.weights_bytes(), 988_097_824);
        assert_eq!(package.quantization(), None);
    }

    #[test]
    fn a_chat_template_of_its_own_comes_with_the_model() {
        let mut files = qwen_small();
        files.push(git("chat_template.jinja", 2_500));

        let packages = ModelPackage::in_repository(&files);

        assert!(names(&packages[0]).contains(&"chat_template.jinja"));
    }

    #[test]
    fn weights_in_several_parts_come_with_their_index_in_order() {
        let packages = ModelPackage::in_repository(&qwen_split());

        assert_eq!(packages.len(), 1);
        let package = &packages[0];
        assert_eq!(package.name(), "model.safetensors.index.json");
        assert_eq!(
            names(package),
            [
                "model.safetensors.index.json",
                "config.json",
                "tokenizer.json",
                "tokenizer_config.json",
                "generation_config.json",
                "model-00001-of-00004.safetensors",
                "model-00002-of-00004.safetensors",
                "model-00003-of-00004.safetensors",
                "model-00004-of-00004.safetensors",
            ]
        );
        assert_eq!(
            package.weights_bytes(),
            3_945_441_440 + 3_864_726_352 + 3_864_726_424 + 3_556_377_672
        );
    }

    #[test]
    fn with_both_layouts_of_the_weights_the_single_file_is_taken() {
        let mut files = qwen_split();
        files.push(lfs("model.safetensors", 15 * GIB));

        let packages = ModelPackage::in_repository(&files);

        let found: Vec<&str> = packages.iter().map(ModelPackage::name).collect();
        assert_eq!(found, ["model.safetensors"]);
        assert!(
            !names(&packages[0])
                .iter()
                .any(|name| name.starts_with("model-"))
        );
    }

    #[test]
    fn other_weights_and_files_in_folders_are_left_out() {
        let mut files = qwen_small();
        files.extend([
            lfs("consolidated.safetensors", 1_000),
            lfs("pytorch_model.bin", 1_000),
            lfs("onnx/model.onnx", 1_000),
            lfs("original/model.safetensors", 1_000),
            git("original/config.json", 100),
        ]);

        let packages = ModelPackage::in_repository(&files);

        assert_eq!(packages.len(), 1);
        assert_eq!(packages[0].files().len(), 5);
    }

    #[test]
    fn a_safetensors_model_missing_a_file_the_engine_needs_is_not_offered() {
        let lacking = [
            without(qwen_small(), "config.json"),
            without(qwen_small(), "tokenizer.json"),
            without(qwen_small(), "tokenizer_config.json"),
            without(qwen_small(), "model.safetensors"),
            without(qwen_split(), "model-00003-of-00004.safetensors"),
            without(qwen_split(), "model.safetensors.index.json"),
        ];

        for files in lacking {
            assert_eq!(ModelPackage::in_repository(&files), [], "{files:?}");
        }
    }

    /// The files of a model whose weights are in parts of these names.
    fn in_parts(parts: &[&str]) -> Vec<ModelFile> {
        let mut files = without(qwen_small(), "model.safetensors");
        files.push(git("model.safetensors.index.json", 27_752));
        files.extend(parts.iter().map(|name| lfs(name, GIB)));
        files
    }

    #[test]
    fn parts_are_told_by_their_numbers_however_their_publisher_writes_them() {
        let written = [
            // DeepSeek-R1-Distill-Qwen-7B.
            vec![
                "model-00001-of-000002.safetensors",
                "model-00002-of-000002.safetensors",
            ],
            // Kimi-Dev-72B, in eighty parts.
            vec!["model-1-of-2.safetensors", "model-2-of-2.safetensors"],
            // Marco-LLM-ES: from 0, their count at the end.
            vec![
                "model-00000-of-00002.safetensors",
                "model-00001-of-00002.safetensors",
            ],
            // gpt-oss-20b: from 0, the last number at the end.
            vec![
                "model-00000-of-00002.safetensors",
                "model-00001-of-00002.safetensors",
                "model-00002-of-00002.safetensors",
            ],
        ];

        for parts in written {
            let packages = ModelPackage::in_repository(&in_parts(&parts));

            assert_eq!(packages.len(), 1, "{parts:?}");
            assert!(names(&packages[0]).ends_with(&parts), "{parts:?}");
        }
    }

    #[test]
    fn parts_numbered_from_zero_with_one_missing_are_not_offered() {
        let lacking = [
            vec![
                "model-00000-of-00003.safetensors",
                "model-00002-of-00003.safetensors",
            ],
            vec!["model-00000-of-00003.safetensors"],
            vec![
                "model-00002-of-00003.safetensors",
                "model-00003-of-00003.safetensors",
            ],
        ];

        for parts in lacking {
            let files = in_parts(&parts);

            assert_eq!(ModelPackage::in_repository(&files), [], "{parts:?}");
        }
    }

    #[test]
    fn parts_that_do_not_agree_on_their_count_are_not_offered() {
        let mut files = without(qwen_split(), "model-00004-of-00004.safetensors");
        files.push(lfs("model-00004-of-00005.safetensors", 1_000));

        assert_eq!(ModelPackage::in_repository(&files), []);
    }

    #[test]
    fn a_repository_may_offer_both_formats() {
        let mut files = qwen_small();
        files.push(lfs("qwen2.5-0.5b-instruct-q4_k_m.gguf", 491_400_032));

        let formats: Vec<ModelFormat> = ModelPackage::in_repository(&files)
            .iter()
            .map(ModelPackage::format)
            .collect();

        assert_eq!(formats, [ModelFormat::Gguf, ModelFormat::Safetensors]);
    }

    #[test]
    fn a_gguf_file_s_name_tells_its_quality_and_a_safetensors_model_is_unquantized() {
        let gguf = |name: &str| ModelPackage::new(ModelFormat::Gguf, vec![lfs(name, 1)]).unwrap();
        let safetensors = ModelPackage::in_repository(&qwen_small()).remove(0);

        assert_eq!(safetensors.quality(), Some(Quality::Unquantized));
        assert_eq!(
            gguf("model-BF16.gguf").quality(),
            Some(Quality::Unquantized)
        );
        assert_eq!(gguf("model-Q8_0.gguf").quality(), Some(Quality::Fine));
        assert_eq!(gguf("model.gguf").quality(), None);
    }

    #[test]
    fn a_package_is_rebuilt_from_its_format_and_files_main_file_first() {
        let files = vec![lfs("model.safetensors", 10), git("config.json", 2)];

        let package = ModelPackage::new(ModelFormat::Safetensors, files.clone()).unwrap();

        assert_eq!(package.name(), "model.safetensors");
        assert_eq!(package.main_file(), &files[0]);
        assert_eq!(package.files(), files);
    }

    #[test]
    fn a_split_gguf_package_is_rebuilt_from_all_its_parts_in_order() {
        let whole = ModelPackage::in_repository(&split_gguf()).remove(0);
        let rebuilt = |files: Vec<ModelFile>| ModelPackage::new(ModelFormat::Gguf, files);

        assert_eq!(rebuilt(whole.files().to_vec()), Ok(whole.clone()));
        let out_of_order = split_gguf();
        let first_only = whole.files()[..1].to_vec();
        let other_model = vec![
            whole.files()[0].clone(),
            whole.files()[1].clone(),
            lfs(
                "../elsewhere/Qwen3.8-Flash-Next-UD-IQ1_S-00003-of-00003.gguf",
                1,
            ),
        ];
        for files in [out_of_order, first_only, other_model] {
            assert_eq!(
                rebuilt(files.clone()),
                Err(DomainError::InvalidPackage),
                "{files:?}"
            );
        }
    }

    #[test]
    fn a_package_without_files_or_of_several_gguf_models_is_rejected() {
        let two = vec![lfs("a-Q4_0.gguf", 1), lfs("b-Q4_0.gguf", 1)];

        assert_eq!(
            ModelPackage::new(ModelFormat::Gguf, vec![]),
            Err(DomainError::InvalidPackage)
        );
        assert_eq!(
            ModelPackage::new(ModelFormat::Safetensors, vec![]),
            Err(DomainError::InvalidPackage)
        );
        assert_eq!(
            ModelPackage::new(ModelFormat::Gguf, two),
            Err(DomainError::InvalidPackage)
        );
    }

    #[test]
    fn a_safetensors_file_outside_the_model_s_folder_is_rejected() {
        // Its files are written in, and deleted from, one folder: a name
        // with a folder in it could lead out of it.
        for name in [
            "../model.safetensors",
            "sub/config.json",
            "a\\b.json",
            "..",
            ".",
        ] {
            let files = vec![lfs("model.safetensors", 1), git(name, 1)];

            assert_eq!(
                ModelPackage::new(ModelFormat::Safetensors, files),
                Err(DomainError::InvalidPackage),
                "{name}"
            );
        }
    }

    #[test]
    fn a_remote_package_gives_each_of_its_files_with_its_repository() {
        let repository = RepositoryId::new("Qwen/Qwen2.5-0.5B-Instruct").unwrap();
        let package = ModelPackage::in_repository(&qwen_small()).remove(0);
        let remote = RemotePackage {
            repository: repository.clone(),
            package: package.clone(),
        };

        let files: Vec<RemoteFile> = remote.files().collect();

        assert_eq!(files.len(), 5);
        assert!(files.iter().all(|file| file.repository == repository));
        assert_eq!(files[0].file, *package.main_file());
    }
}
