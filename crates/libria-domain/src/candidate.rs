use crate::package::{gguf_models, is_whole_gguf, missing_safetensors_file};
use crate::{ModelFile, ModelFormat, ModelPackage, Quality, Quantization, Sha256};

/// What a candidate's files are, as their names tell.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CandidateForm {
    /// A whole model: one GGUF file, every part of a split one, or a
    /// safetensors model with every file its engine reads.
    Model,
    /// A file that goes with a model and cannot chat alone (see
    /// [`ModelFile::is_companion_among`]).
    Companion,
    /// A split GGUF model without all its parts, or safetensors weights
    /// without some file the engine reads: the tokenizer, the
    /// configuration, or a part of the weights. Or, as its header tells, a
    /// GGUF file that lacks some layers of its model.
    Incomplete,
}

/// One model a repository offers, or seems to offer: what a
/// [`Verdict`](crate::Verdict) is about. Unlike a [`ModelPackage`], which
/// is only what can be downloaded and loaded, a candidate may be a file
/// that looks like a model and is not one, so that a verdict can say why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Candidate {
    format: ModelFormat,
    name: String,
    form: CandidateForm,
    weights_bytes: u64,
    quantization: Option<Quantization>,
    missing_file: Option<String>,
}

impl Candidate {
    /// The model `package` holds, which is whole.
    pub fn of_package(package: &ModelPackage) -> Self {
        Self {
            format: package.format(),
            name: package.name().to_owned(),
            form: CandidateForm::Model,
            weights_bytes: package.weights_bytes(),
            quantization: package.quantization().cloned(),
            missing_file: None,
        }
    }

    /// Every candidate of a repository holding `files`, GGUF ones first
    /// in the order listed: each GGUF file, companions included, but each
    /// split model once, where one of its parts is first listed, named after
    /// the part numbered lowest and weighing all its parts; then its
    /// safetensors model, whole (see [`ModelPackage::in_repository`]) or,
    /// when some file the engine reads is missing, incomplete, named after
    /// its first weights file and weighing all of them.
    pub fn in_repository(files: &[ModelFile]) -> Vec<Self> {
        gguf_models(files)
            .iter()
            .filter_map(|parts| Self::of_gguf_model(parts, files))
            .chain(safetensors_candidate(files))
            .collect()
    }

    /// The same, when only the `names` of the repository's files are known,
    /// as in the results of a search: the candidates weigh 0, and a
    /// companion that only its size tells passes for a model.
    pub fn named(names: &[String]) -> Vec<Self> {
        // Stands for the checksums, which no candidate keeps nor gives.
        let Ok(no_checksum) = Sha256::from_hex(&"0".repeat(64)) else {
            return Vec::new();
        };
        let files: Vec<ModelFile> = names
            .iter()
            .filter_map(|name| ModelFile::new(name, 0, no_checksum.clone()).ok())
            .collect();
        Self::in_repository(&files)
    }

    /// The candidate made of the GGUF files `parts` of `repository`, one
    /// file or the parts found of a split model, in order; `None` without
    /// any.
    fn of_gguf_model(parts: &[&ModelFile], repository: &[ModelFile]) -> Option<Self> {
        let first = parts.first()?;
        let form = if first.is_companion_among(repository) {
            CandidateForm::Companion
        } else if is_whole_gguf(parts.iter().copied()) {
            CandidateForm::Model
        } else {
            CandidateForm::Incomplete
        };
        Some(Self {
            format: ModelFormat::Gguf,
            name: first.name().to_owned(),
            form,
            weights_bytes: parts.iter().map(|part| part.size_bytes()).sum(),
            quantization: first.quantization().cloned(),
            missing_file: None,
        })
    }

    /// The format it is in, which decides the engine that would run it.
    pub fn format(&self) -> ModelFormat {
        self.format
    }

    /// Its name: the path of its main file in the repository.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// What its files are.
    pub fn form(&self) -> CandidateForm {
        self.form
    }

    /// The first file an incomplete safetensors model lacks, in the order its
    /// engine checks them: `tokenizer.json`, for one that only ships the
    /// older `tokenizer.model`. `None` when it is a part of the weights, or
    /// of a split GGUF model, whose names vary too much to say which.
    pub fn missing_file(&self) -> Option<&str> {
        self.missing_file.as_deref()
    }

    /// How much of the model's precision its weights keep, as far as the
    /// files' names tell.
    pub fn quality(&self) -> Option<Quality> {
        Quality::named(self.format, self.quantization())
    }

    /// The size of its weights, in bytes, as stored; 0 when only its name
    /// is known (see [`Self::named`]).
    pub fn weights_bytes(&self) -> u64 {
        self.weights_bytes
    }

    /// The quantization its GGUF file's name says, if any.
    pub fn quantization(&self) -> Option<&Quantization> {
        self.quantization.as_ref()
    }
}

/// The safetensors candidate of a repository holding `files`: its whole
/// model when it has one, otherwise its weights, incomplete, when it holds
/// any.
fn safetensors_candidate(files: &[ModelFile]) -> Option<Candidate> {
    let whole = ModelPackage::in_repository(files)
        .into_iter()
        .find(|package| package.format() == ModelFormat::Safetensors);
    if let Some(package) = whole {
        return Some(Candidate::of_package(&package));
    }
    let mut weights = files
        .iter()
        .filter(|file| file.name().ends_with(".safetensors"))
        .peekable();
    let name = weights.peek()?.name().to_owned();
    Some(Candidate {
        format: ModelFormat::Safetensors,
        name,
        form: CandidateForm::Incomplete,
        weights_bytes: weights.map(ModelFile::size_bytes).sum(),
        quantization: None,
        missing_file: missing_safetensors_file(files).map(str::to_owned),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{GitBlobSha1, Sha256};

    const GIB: u64 = 1024 * 1024 * 1024;

    fn lfs(name: &str, size_bytes: u64) -> ModelFile {
        ModelFile::new(
            name,
            size_bytes,
            Sha256::from_hex(&"ab".repeat(32)).unwrap(),
        )
        .unwrap()
    }

    fn git(name: &str, size_bytes: u64) -> ModelFile {
        ModelFile::new(
            name,
            size_bytes,
            GitBlobSha1::from_hex(&"cd".repeat(20)).unwrap(),
        )
        .unwrap()
    }

    fn forms(candidates: &[Candidate]) -> Vec<(&str, CandidateForm)> {
        candidates
            .iter()
            .map(|candidate| (candidate.name(), candidate.form()))
            .collect()
    }

    #[test]
    fn a_prediction_head_is_told_from_the_models_beside_it() {
        let files = [
            lfs("DeepSeek-V4-Flash-MTP-F32.gguf", 4 * GIB),
            lfs("DeepSeek-V4-Flash-IQ2.gguf", 80 * GIB),
            lfs("DeepSeek-V4-Flash-MTP-IQ2.gguf", 83 * GIB),
        ];

        let candidates = Candidate::in_repository(&files);

        assert_eq!(
            forms(&candidates),
            [
                ("DeepSeek-V4-Flash-MTP-F32.gguf", CandidateForm::Companion),
                ("DeepSeek-V4-Flash-IQ2.gguf", CandidateForm::Model),
                ("DeepSeek-V4-Flash-MTP-IQ2.gguf", CandidateForm::Model),
            ]
        );
        let offered = ModelPackage::in_repository(&files);
        let names: Vec<&str> = offered.iter().map(ModelPackage::name).collect();
        assert_eq!(
            names,
            [
                "DeepSeek-V4-Flash-IQ2.gguf",
                "DeepSeek-V4-Flash-MTP-IQ2.gguf"
            ]
        );
    }

    #[test]
    fn every_gguf_file_is_a_candidate_whatever_it_holds() {
        let files = [
            git("README.md", 4_000),
            lfs("Qwen3.8-27B-Q4_0.gguf", 15 * GIB),
            lfs("mmproj-F16.gguf", GIB),
            lfs("MTP/mtp-Qwen3.8-27B-Q4_0.gguf", GIB),
            lfs("BF16/Qwen3.8-27B-BF16-00002-of-00002.gguf", 20 * GIB),
            lfs("BF16/Qwen3.8-27B-BF16-00001-of-00002.gguf", 30 * GIB),
            lfs("imatrix_unsloth.gguf", 1_000),
            lfs("Q8_0/Qwen3.8-27B-Q8_0-00001-of-00002.gguf", 20 * GIB),
            lfs("Qwen4-35B-A3B-Uncensored-LoRA.gguf", GIB),
        ];

        let candidates = Candidate::in_repository(&files);

        assert_eq!(
            forms(&candidates),
            [
                ("Qwen3.8-27B-Q4_0.gguf", CandidateForm::Model),
                ("mmproj-F16.gguf", CandidateForm::Companion),
                ("MTP/mtp-Qwen3.8-27B-Q4_0.gguf", CandidateForm::Companion),
                (
                    "BF16/Qwen3.8-27B-BF16-00001-of-00002.gguf",
                    CandidateForm::Model
                ),
                ("imatrix_unsloth.gguf", CandidateForm::Companion),
                // Its second part is missing.
                (
                    "Q8_0/Qwen3.8-27B-Q8_0-00001-of-00002.gguf",
                    CandidateForm::Incomplete
                ),
                (
                    "Qwen4-35B-A3B-Uncensored-LoRA.gguf",
                    CandidateForm::Companion
                ),
            ]
        );
        let model = &candidates[0];
        assert_eq!(model.format(), ModelFormat::Gguf);
        assert_eq!(model.weights_bytes(), 15 * GIB);
        assert_eq!(model.quantization().map(Quantization::label), Some("Q4_0"));
        let split = &candidates[3];
        assert_eq!(split.weights_bytes(), 50 * GIB);
        assert_eq!(split.quantization().map(Quantization::label), Some("BF16"));
        assert_eq!(candidates[5].weights_bytes(), 20 * GIB);
    }

    #[test]
    fn a_whole_safetensors_model_is_a_candidate_as_its_package() {
        let files = [
            git("config.json", 659),
            lfs("model.safetensors", 988_097_824),
            git("tokenizer.json", 7_031_645),
            git("tokenizer_config.json", 7_305),
        ];

        let candidates = Candidate::in_repository(&files);

        let package = ModelPackage::in_repository(&files).remove(0);
        assert_eq!(candidates, [Candidate::of_package(&package)]);
        assert_eq!(candidates[0].form(), CandidateForm::Model);
        assert_eq!(candidates[0].format(), ModelFormat::Safetensors);
        assert_eq!(candidates[0].weights_bytes(), 988_097_824);
        assert_eq!(candidates[0].quantization(), None);
    }

    #[test]
    fn safetensors_weights_without_their_tokenizer_are_an_incomplete_candidate() {
        // Older repositories ship a SentencePiece tokenizer.model only.
        let files = [
            git("config.json", 600),
            lfs("model-00001-of-00002.safetensors", 5 * GIB),
            lfs("model-00002-of-00002.safetensors", 2 * GIB),
            git("model.safetensors.index.json", 20_000),
            lfs("tokenizer.model", 500_000),
            git("tokenizer_config.json", 1_000),
        ];

        let candidates = Candidate::in_repository(&files);

        assert_eq!(
            forms(&candidates),
            [(
                "model-00001-of-00002.safetensors",
                CandidateForm::Incomplete
            )]
        );
        assert_eq!(candidates[0].format(), ModelFormat::Safetensors);
        assert_eq!(candidates[0].weights_bytes(), 7 * GIB);
    }

    #[test]
    fn an_incomplete_safetensors_candidate_names_the_first_file_it_lacks() {
        let whole = [
            git("config.json", 659),
            git("tokenizer.json", 7_031_645),
            git("tokenizer_config.json", 7_305),
            lfs("model.safetensors", GIB),
            // The old form of a tokenizer, which the engine does not read.
            lfs("tokenizer.model", 500_000),
        ];
        // What it lacks once `names` are taken from its files.
        let lacking = |names: &[&str]| {
            let files: Vec<ModelFile> = whole
                .iter()
                .filter(|file| !names.contains(&file.name()))
                .cloned()
                .chain([lfs("adapter_model.safetensors", 1_000)])
                .collect();
            let candidate = Candidate::in_repository(&files).remove(0);
            candidate.missing_file().map(str::to_owned)
        };

        assert_eq!(lacking(&[]), None);
        assert_eq!(
            lacking(&["tokenizer.json"]).as_deref(),
            Some("tokenizer.json")
        );
        assert_eq!(
            lacking(&["model.safetensors", "tokenizer_config.json"]).as_deref(),
            Some("tokenizer_config.json")
        );
        assert_eq!(
            lacking(&["model.safetensors"]).as_deref(),
            Some("model.safetensors")
        );
    }

    #[test]
    fn a_candidate_lacking_some_part_does_not_say_which() {
        // Names are all there is to go by, and publishers vary them.
        let files = [
            git("config.json", 600),
            git("tokenizer.json", 7_031_645),
            git("tokenizer_config.json", 7_305),
            git("model.safetensors.index.json", 20_000),
            lfs("model-00001-of-00002.safetensors", 5 * GIB),
        ];

        let candidates = Candidate::in_repository(&files);

        assert_eq!(candidates[0].form(), CandidateForm::Incomplete);
        assert_eq!(candidates[0].missing_file(), None);
    }

    #[test]
    fn a_repository_without_model_files_has_no_candidate() {
        let files = [git("README.md", 4_000), git("config.json", 600)];

        assert!(Candidate::in_repository(&files).is_empty());
    }

    #[test]
    fn a_split_model_is_the_candidate_its_package_makes() {
        let files = [
            lfs("m-Q8_0-00002-of-00002.gguf", 20),
            lfs("m-Q8_0-00001-of-00002.gguf", 10),
        ];

        let candidates = Candidate::in_repository(&files);

        let package = ModelPackage::in_repository(&files).remove(0);
        assert_eq!(candidates, [Candidate::of_package(&package)]);
        assert_eq!(candidates[0].weights_bytes(), 30);
    }

    #[test]
    fn a_package_makes_a_whole_candidate() {
        let package =
            ModelPackage::new(ModelFormat::Gguf, vec![lfs("model-Q8_0.gguf", 8 * GIB)]).unwrap();

        let candidate = Candidate::of_package(&package);

        assert_eq!(candidate.name(), "model-Q8_0.gguf");
        assert_eq!(candidate.form(), CandidateForm::Model);
        assert_eq!(candidate.weights_bytes(), 8 * GIB);
        assert_eq!(
            candidate.quantization().map(Quantization::label),
            Some("Q8_0")
        );
    }

    #[test]
    fn names_alone_tell_the_candidates_of_a_repository_but_not_their_size() {
        let names = [
            "README.md",
            "Qwen3.8-27B-Q4_0.gguf",
            "mmproj-F16.gguf",
            "BF16/Qwen3.8-27B-BF16-00001-of-00002.gguf",
            "BF16/Qwen3.8-27B-BF16-00002-of-00002.gguf",
            "model.safetensors",
        ]
        .map(str::to_owned);

        let candidates = Candidate::named(&names);

        assert_eq!(
            forms(&candidates),
            [
                ("Qwen3.8-27B-Q4_0.gguf", CandidateForm::Model),
                ("mmproj-F16.gguf", CandidateForm::Companion),
                (
                    "BF16/Qwen3.8-27B-BF16-00001-of-00002.gguf",
                    CandidateForm::Model
                ),
                ("model.safetensors", CandidateForm::Incomplete),
            ]
        );
        assert!(candidates.iter().all(|one| one.weights_bytes() == 0));
        assert_eq!(
            candidates[0].quantization().map(Quantization::label),
            Some("Q4_0")
        );
    }
}
