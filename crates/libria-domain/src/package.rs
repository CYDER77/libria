use std::path::{Component, Path};

use crate::{DomainError, ModelFile, ModelFormat, Quantization, RemoteFile, RepositoryId};

/// The files that make up one model of a catalogue repository: one GGUF
/// file, or the files of a safetensors model (its configuration, its
/// tokenizer and its weights). They are downloaded together, and the
/// model enters the library only once every one of them is there.
///
/// The first file is the package's main file, which names it: the GGUF
/// file itself, or the safetensors weights (`model.safetensors`, or the
/// index of their parts).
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
    /// no file, when a GGUF package has more than one, or when a file of a
    /// safetensors package is not a plain name: its files sit side by side
    /// in one folder, and a name with a folder in it could lead out of it.
    pub fn new(format: ModelFormat, files: Vec<ModelFile>) -> Result<Self, DomainError> {
        let valid = match format {
            ModelFormat::Gguf => files.len() == 1,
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
    /// - each GGUF file, but not the parts of a model split into several
    ///   files, which cannot be loaded alone and are not supported yet, nor
    ///   the multi-token prediction heads, which cannot chat alone;
    /// - the safetensors model at the repository's root, when it has every
    ///   file the engine reads: `config.json`, `tokenizer.json`,
    ///   `tokenizer_config.json`, and its weights, `model.safetensors` (taken
    ///   first when both are there) or `model.safetensors.index.json` and
    ///   every part `model-NNNNN-of-MMMMM.safetensors`; with
    ///   `generation_config.json` and `chat_template.jinja` when there.
    ///   Other files are left out: other formats of the weights (`.bin`,
    ///   ONNX, `consolidated.safetensors`), the folders, the README.
    pub fn in_repository(files: &[ModelFile]) -> Vec<Self> {
        let gguf = files
            .iter()
            .filter(|file| {
                is_gguf(file.name())
                    && !file.is_split_part()
                    && !file.is_multi_token_prediction_head()
            })
            .map(|file| Self {
                format: ModelFormat::Gguf,
                files: vec![file.clone()],
            });
        gguf.chain(safetensors_model(files)).collect()
    }

    /// Its format, which decides the engine that loads it.
    pub fn format(&self) -> ModelFormat {
        self.format
    }

    /// The file that names it: the GGUF file, or the safetensors weights.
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

    /// The size of all its files together, in bytes.
    pub fn size_bytes(&self) -> u64 {
        self.files.iter().map(ModelFile::size_bytes).sum()
    }

    /// The size of its weights, in bytes, as stored: the GGUF file, or the
    /// `*.safetensors` files. What the model takes in memory depends on it.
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

    /// Whether its weights are plain floats rather than compressed: always
    /// for a safetensors model, for a GGUF file whose name says F16, BF16
    /// or F32. Such a model takes about two bytes per weight or more.
    pub fn is_unquantized(&self) -> bool {
        match self.format {
            ModelFormat::Gguf => self.quantization().is_some_and(Quantization::is_float),
            ModelFormat::Safetensors => true,
        }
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
    let count = parts.first().map(|(_, count, _)| *count)?;
    let complete = parts.len() == usize::try_from(count).ok()?
        && parts
            .iter()
            .zip(1..)
            .all(|((number, of, _), expected)| *number == expected && *of == count);
    complete.then(|| parts.into_iter().map(|(_, _, file)| file.clone()).collect())
}

/// The part number and the part count of a weights part named
/// `model-NNNNN-of-MMMMM.safetensors`, as transformers names them.
fn part_numbers(name: &str) -> Option<(u32, u32)> {
    let numbers = name.strip_prefix("model-")?.strip_suffix(".safetensors")?;
    let (number, count) = numbers.split_once("-of-")?;
    let digits = |text: &str| {
        (text.len() == 5 && text.bytes().all(|byte| byte.is_ascii_digit()))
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
    fn the_parts_of_a_split_gguf_model_and_its_prediction_heads_are_no_model() {
        let files = [
            lfs("Qwen3.8-Flash-Next-Q4_K_M.gguf", 40 * GIB),
            lfs("MTP/mtp-Qwen3.8-Flash-Next-Q4_K_M.gguf", 3 * GIB),
            lfs("F16/Qwen3.8-Flash-Next-F16-00001-of-00002.gguf", 50 * GIB),
            lfs("F16/Qwen3.8-Flash-Next-F16-00002-of-00002.gguf", 40 * GIB),
        ];

        let packages = ModelPackage::in_repository(&files);

        let found: Vec<&str> = packages.iter().map(ModelPackage::name).collect();
        assert_eq!(found, ["Qwen3.8-Flash-Next-Q4_K_M.gguf"]);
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
    fn only_float_weights_are_unquantized() {
        let gguf = |name: &str| ModelPackage::new(ModelFormat::Gguf, vec![lfs(name, 1)]).unwrap();
        let safetensors = ModelPackage::in_repository(&qwen_small()).remove(0);

        assert!(safetensors.is_unquantized());
        for name in ["model-F16.gguf", "model-BF16.gguf", "model-f32.gguf"] {
            assert!(gguf(name).is_unquantized(), "{name}");
        }
        for name in [
            "model-Q4_K_M.gguf",
            "model-Q8_0.gguf",
            "model-MXFP4.gguf",
            "model.gguf",
        ] {
            assert!(!gguf(name).is_unquantized(), "{name}");
        }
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
    fn a_package_without_files_or_with_several_gguf_files_is_rejected() {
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
