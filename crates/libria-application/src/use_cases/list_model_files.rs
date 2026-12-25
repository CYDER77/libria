use libria_domain::{
    Access, Candidate, CandidateForm, ConversationMemory, Judgement, MemoryFit, ModelFormat,
    ModelPackage, Quality, RemotePackage, RepositoryId, Verdict, estimate_memory_fit,
    estimate_memory_needed, memory_margin,
};

use super::download::bytes_on_disk;
use super::judge_repository::{EngineDescriptions, judge_repository};
use super::suggestion::Suggestion;
use crate::ApplicationError;
use crate::ports::{ModelCatalog, ModelDownloader, SystemMemory};

/// The models of a repository, as the user chooses among them, and the
/// memory the estimates were made for.
///
/// The fields are public because it is plain data: no rule links them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepositoryFiles {
    /// The memory the computer had to spare when the files were listed,
    /// or `None` when the system did not say.
    pub available_memory: Option<u64>,
    /// The models, smallest first.
    pub files: Vec<FileChoice>,
    /// Which of them to choose, unless the user knows better.
    pub suggestion: Suggestion,
    /// What looks like a model and cannot be downloaded as one, smallest
    /// first: the files that go with a model, a split model or a safetensors
    /// one without all its files. Each unusable, with why.
    pub set_aside: Vec<Judgement>,
}

/// One model the user may download, with what helps them choose it.
///
/// The fields are public because it is plain data: no rule links them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileChoice {
    /// The model: its format and its files, each with its name, size and
    /// checksum, the main one first.
    pub package: ModelPackage,
    /// Whether LibrIA can run it, as far as the catalogue tells.
    pub verdict: Verdict,
    /// Whether it is likely to fit in the memory to spare, or `None` when
    /// the system did not say how much there is.
    pub memory_fit: Option<MemoryFit>,
    /// The memory it likely needs once loaded (see
    /// [`estimate_memory_needed`]), to compare with the memory to spare.
    pub memory_needed: u64,
    /// The bytes of its files earlier downloads left on disk, which the
    /// next one continues from; 0 when there are none.
    pub partial_bytes: u64,
}

impl FileChoice {
    /// Whether its header is worth reading before it is downloaded (see
    /// [`check_remote_file`](super::check_remote_file)): it may tell what
    /// the catalogue does not say, or prove finer than its name a file said
    /// to be coarse, as many of Unsloth's "UD-" files are.
    pub fn is_worth_checking(&self) -> bool {
        self.package.format() == ModelFormat::Gguf
            && match &self.verdict {
                Verdict::NotJudged(_) => true,
                Verdict::Usable | Verdict::UsableWithWarnings(_) => {
                    self.package.quality().is_some_and(Quality::is_coarse)
                }
                Verdict::Unusable(_) => false,
            }
    }
}

/// Use case: the user opens a repository of the catalogue to choose a
/// model, often among several quantizations of one. Gives the models that
/// can be loaded from it, smallest first: each GGUF file, each split model
/// with all its parts, and the safetensors model with the files it needs,
/// the others left out (see
/// [`ModelPackage::in_repository`]). Each comes with whether it is likely
/// to fit in the memory the computer has to spare now, with a useful context
/// window (see [`estimate_memory_fit`]), and the bytes earlier downloads
/// left. Its weights count for what they take once loaded: a safetensors
/// model stored in F32 needs half the memory of its files.
///
/// What a conversation takes is read once per format, from the smallest
/// model: quantizations of one model share it, and in a repository of
/// several models the smallest cannot make a larger one look too large.
///
/// Each comes too with whether LibrIA can run it (see
/// [`judge_repository`]), from what the catalogue says, without reading any
/// file. When the catalogue lists the files and fails to say the rest, the
/// models are not judged: the download will check them.
///
/// A gated repository is listed only when it lets the user in, since the
/// catalogue hides what a download needs of it from the others: the error is
/// then `CatalogError::AccessRefused`, with the reason, before any
/// download.
///
/// A file on disk that cannot be measured counts as none: the download
/// itself will say what is wrong.
pub fn list_model_files(
    catalog: &dyn ModelCatalog,
    engines: &EngineDescriptions<'_>,
    memory: &dyn SystemMemory,
    downloader: &dyn ModelDownloader,
    repository: &RepositoryId,
) -> Result<RepositoryFiles, ApplicationError> {
    let available_memory = memory.available_bytes();
    let facts = catalog.facts(repository).unwrap_or_default();
    if facts.gated {
        catalog.check_access(repository)?;
    }
    let listed = catalog.list_files(repository)?;
    let packages = ModelPackage::in_repository(&listed);
    let gguf = conversation_memory(catalog, repository, &packages, ModelFormat::Gguf);
    let safetensors = conversation_memory(catalog, repository, &packages, ModelFormat::Safetensors);
    let conversation_in = |format: ModelFormat| match format {
        ModelFormat::Gguf => gguf,
        ModelFormat::Safetensors => safetensors,
    };
    let (models, mut set_aside): (Vec<Judgement>, Vec<Judgement>) =
        [ModelFormat::Gguf, ModelFormat::Safetensors]
            .into_iter()
            .flat_map(|format| {
                let conversation = conversation_in(format);
                judge_repository(
                    engines.of(format),
                    memory,
                    &listed,
                    &facts,
                    Access::Granted,
                    conversation,
                )
            })
            .partition(|judgement| judgement.candidate.form() == CandidateForm::Model);
    let mut files: Vec<FileChoice> = packages
        .into_iter()
        .map(|package| {
            let conversation = conversation_in(package.format());
            let weights = engines
                .of(package.format())
                .abilities()
                .loaded_weights_bytes(
                    package.weights_bytes(),
                    facts.of(package.format()).weight_count,
                    facts.of(package.format()).architecture.as_deref(),
                );
            let remote = RemotePackage {
                repository: repository.clone(),
                package,
            };
            FileChoice {
                verdict: verdict_on(&remote.package, &models),
                memory_fit: available_memory.map(|available| {
                    let total = memory.total_bytes().unwrap_or(available);
                    estimate_memory_fit(weights, &conversation, available, total)
                }),
                memory_needed: estimate_memory_needed(weights, &conversation),
                partial_bytes: bytes_on_disk(downloader, &remote),
                package: remote.package,
            }
        })
        .collect();
    files.sort_by_key(|choice| choice.package.size_bytes());
    let total_memory = memory.total_bytes().or(available_memory);
    let suggestion = Suggestion::among(&files, memory_margin(total_memory.unwrap_or(0)));
    set_aside.sort_by_key(|judgement| judgement.candidate.weights_bytes());
    Ok(RepositoryFiles {
        available_memory,
        files,
        suggestion,
        set_aside,
    })
}

/// What a conversation takes in the models of `packages` in `format`, asked
/// of the smallest; not known when there is none, or when the catalogue does
/// not say.
fn conversation_memory(
    catalog: &dyn ModelCatalog,
    repository: &RepositoryId,
    packages: &[ModelPackage],
    format: ModelFormat,
) -> ConversationMemory {
    packages
        .iter()
        .filter(|package| package.format() == format)
        .min_by_key(|package| package.weights_bytes())
        .and_then(|smallest| {
            let package = RemotePackage {
                repository: repository.clone(),
                package: smallest.clone(),
            };
            catalog.conversation_memory(&package).ok()
        })
        .unwrap_or_default()
}

/// The verdict on `package` among `judgements`, those of its repository's
/// models: every package is one of them.
fn verdict_on(package: &ModelPackage, judgements: &[Judgement]) -> Verdict {
    let candidate = Candidate::of_package(package);
    judgements
        .iter()
        .find(|judgement| judgement.candidate == candidate)
        .map_or(Verdict::NotJudged(Vec::new()), |judgement| {
            judgement.verdict.clone()
        })
}

#[cfg(test)]
mod tests {
    use libria_domain::{
        AccessRefusal, CatalogTemplate, ChatTemplate, EngineAbilities, FormatFacts, GitBlobSha1,
        MissingFact, ModelFile, ModelFormat, Quantization, Reason, RemoteFile, RepositoryFacts,
        Sha256, Warning,
    };

    use super::*;
    use crate::fakes::{
        FakeEngineDescription, FakeModelCatalog, FakeModelDownloader, FakeSystemMemory,
        gguf_abilities,
    };
    use crate::ports::CatalogError;

    const GIB: u64 = 1024 * 1024 * 1024;

    fn repository() -> RepositoryId {
        RepositoryId::new("Qwen/Qwen2.5-7B-Instruct-GGUF").unwrap()
    }

    fn file(name: &str, size_bytes: u64) -> ModelFile {
        ModelFile::new(
            name,
            size_bytes,
            Sha256::from_hex(&"ab".repeat(32)).unwrap(),
        )
        .unwrap()
    }

    fn catalog_with(files: Vec<ModelFile>) -> FakeModelCatalog {
        FakeModelCatalog::default().with_files(repository(), files)
    }

    fn list(
        catalog: &FakeModelCatalog,
        memory: FakeSystemMemory,
        downloader: &FakeModelDownloader,
    ) -> RepositoryFiles {
        list_with(catalog, &memory, downloader).unwrap()
    }

    /// Lists the files for engines that run Qwen2, in either format.
    fn list_with(
        catalog: &FakeModelCatalog,
        memory: &FakeSystemMemory,
        downloader: &FakeModelDownloader,
    ) -> Result<RepositoryFiles, ApplicationError> {
        // As candle does, it turns the weights into numbers of two bytes.
        let safetensors = EngineAbilities {
            format: ModelFormat::Safetensors,
            loaded_number_bytes: Some(2),
            ..gguf_abilities()
        };
        let engines = EngineDescriptions {
            gguf: &FakeEngineDescription::new(gguf_abilities()),
            safetensors: &FakeEngineDescription::new(safetensors),
        };
        list_model_files(catalog, &engines, memory, downloader, &repository())
    }

    fn names(listed: &RepositoryFiles) -> Vec<&str> {
        listed
            .files
            .iter()
            .map(|choice| choice.package.name())
            .collect()
    }

    #[test]
    fn the_files_of_a_repository_come_with_their_quantization_smallest_first() {
        let catalog = catalog_with(vec![
            file("qwen2.5-7b-instruct-q8_0.gguf", 8 * GIB),
            file("qwen2.5-7b-instruct-q4_k_m.gguf", 4 * GIB),
            file("qwen2.5-7b-instruct-fp16.gguf", 15 * GIB),
        ]);

        let listed = list(
            &catalog,
            FakeSystemMemory::with_available(16 * GIB),
            &FakeModelDownloader::default(),
        );

        let labels: Vec<_> = listed
            .files
            .iter()
            .map(|choice| choice.package.quantization().map(Quantization::label))
            .collect();
        assert_eq!(labels, [Some("Q4_K_M"), Some("Q8_0"), Some("F16")]);
    }

    #[test]
    fn each_file_says_whether_it_fits_in_the_memory_to_spare() {
        let catalog = catalog_with(vec![
            file("small-q4_k_m.gguf", 4 * GIB),
            file("medium-q8_0.gguf", 8 * GIB),
            file("large-f16.gguf", 15 * GIB),
        ]);

        // 8 GiB need 9.6: less than the margin is left.
        let listed = list(
            &catalog,
            FakeSystemMemory::with_available(10 * GIB),
            &FakeModelDownloader::default(),
        );

        let fits: Vec<_> = listed
            .files
            .iter()
            .map(|choice| choice.memory_fit)
            .collect();
        assert_eq!(
            fits,
            [
                Some(MemoryFit::Fits),
                Some(MemoryFit::Tight),
                Some(MemoryFit::TooLarge)
            ]
        );
        assert_eq!(listed.available_memory, Some(10 * GIB));
    }

    #[test]
    fn when_the_system_does_not_say_its_memory_no_file_gets_an_estimate() {
        let catalog = catalog_with(vec![file("small-q4_k_m.gguf", 4 * GIB)]);

        let listed = list(
            &catalog,
            FakeSystemMemory::unknown(),
            &FakeModelDownloader::default(),
        );

        assert_eq!(listed.available_memory, None);
        assert_eq!(listed.files[0].memory_fit, None);
    }

    #[test]
    fn a_file_partly_downloaded_before_gives_the_bytes_already_on_disk() {
        let partial = file("small-q4_k_m.gguf", 4_000);
        let catalog = catalog_with(vec![partial.clone(), file("other-q8_0.gguf", 8_000)]);
        let downloader = FakeModelDownloader::default().with_partial_file(
            &RemoteFile {
                repository: repository(),
                file: partial,
            },
            1_400,
        );

        let listed = list(&catalog, FakeSystemMemory::unknown(), &downloader);

        let partial_bytes: Vec<_> = listed
            .files
            .iter()
            .map(|choice| choice.partial_bytes)
            .collect();
        assert_eq!(partial_bytes, [1_400, 0]);
    }

    /// A small file kept in Git, of `size_bytes` bytes.
    fn small(name: &str, size_bytes: u64) -> ModelFile {
        ModelFile::new(
            name,
            size_bytes,
            GitBlobSha1::from_hex(&"cd".repeat(20)).unwrap(),
        )
        .unwrap()
    }

    /// The files of a repository holding a safetensors model of 15 GiB of
    /// weights, in two parts, and two GGUF files of the same model.
    fn mixed_repository() -> Vec<ModelFile> {
        vec![
            small(".gitattributes", 1_500),
            small("README.md", 6_000),
            small("config.json", 700),
            small("generation_config.json", 200),
            file("model-00001-of-00002.safetensors", 8 * GIB),
            file("model-00002-of-00002.safetensors", 7 * GIB),
            small("model.safetensors.index.json", 28_000),
            small("tokenizer.json", 7_000_000),
            small("tokenizer_config.json", 7_000),
            file("qwen2.5-7b-instruct-q4_k_m.gguf", 4 * GIB),
            file("qwen2.5-7b-instruct-q8_0.gguf", 8 * GIB),
        ]
    }

    #[test]
    fn a_safetensors_model_is_one_choice_holding_the_files_it_needs_and_no_other() {
        let catalog = catalog_with(mixed_repository());

        let listed = list(
            &catalog,
            FakeSystemMemory::unknown(),
            &FakeModelDownloader::default(),
        );

        let safetensors = listed
            .files
            .iter()
            .find(|choice| choice.package.format() == ModelFormat::Safetensors)
            .unwrap();
        let names: Vec<&str> = safetensors
            .package
            .files()
            .iter()
            .map(ModelFile::name)
            .collect();
        assert_eq!(
            names,
            [
                "model.safetensors.index.json",
                "config.json",
                "tokenizer.json",
                "tokenizer_config.json",
                "generation_config.json",
                "model-00001-of-00002.safetensors",
                "model-00002-of-00002.safetensors",
            ]
        );
        assert_eq!(
            safetensors.package.size_bytes(),
            15 * GIB + 28_000 + 700 + 7_000_000 + 7_000 + 200
        );
    }

    #[test]
    fn the_gguf_files_and_the_safetensors_model_of_a_repository_come_smallest_first() {
        let catalog = catalog_with(mixed_repository());

        let listed = list(
            &catalog,
            FakeSystemMemory::unknown(),
            &FakeModelDownloader::default(),
        );

        assert_eq!(
            names(&listed),
            [
                "qwen2.5-7b-instruct-q4_k_m.gguf",
                "qwen2.5-7b-instruct-q8_0.gguf",
                "model.safetensors.index.json",
            ]
        );
    }

    #[test]
    fn the_memory_a_safetensors_model_needs_counts_its_weights_only() {
        let catalog = catalog_with(vec![
            small("config.json", 700),
            file("model.safetensors", 8 * GIB),
            small("tokenizer.json", 2 * GIB),
            small("tokenizer_config.json", 7_000),
        ]);

        // 8 GiB of weights, a fifth more and the margin fit in 11 GiB; with
        // the tokenizer counted, they would not.
        let listed = list(
            &catalog,
            FakeSystemMemory::with_available(11 * GIB),
            &FakeModelDownloader::default(),
        );

        assert_eq!(listed.files[0].memory_fit, Some(MemoryFit::Fits));
        assert_eq!(
            listed.files[0].memory_needed,
            estimate_memory_needed(8 * GIB, &ConversationMemory::default())
        );
    }

    /// A conversation that takes 1 GiB at its shortest.
    fn hungry() -> ConversationMemory {
        ConversationMemory {
            bytes_per_token: Some(64 * 1_024),
            trained_context: Some(131_072),
        }
    }

    #[test]
    fn what_a_conversation_takes_is_read_once_per_format_in_the_smallest_model() {
        let catalog = catalog_with(mixed_repository())
            .with_conversation_memory("qwen2.5-7b-instruct-q4_k_m.gguf", hungry());

        let listed = list(
            &catalog,
            FakeSystemMemory::with_available(60 * GIB),
            &FakeModelDownloader::default(),
        );

        let needed: Vec<u64> = listed
            .files
            .iter()
            .map(|choice| choice.memory_needed)
            .collect();
        let unknown = ConversationMemory::default();
        assert_eq!(
            needed,
            [
                estimate_memory_needed(4 * GIB, &hungry()),
                estimate_memory_needed(8 * GIB, &hungry()),
                estimate_memory_needed(15 * GIB, &unknown),
            ]
        );
        assert_eq!(
            catalog.memories_read(),
            [
                "qwen2.5-7b-instruct-q4_k_m.gguf",
                "model.safetensors.index.json"
            ]
        );
    }

    #[test]
    fn a_file_said_to_fit_has_room_for_a_useful_conversation() {
        let files = vec![file("qwen2.5-7b-instruct-q4_k_m.gguf", 4 * GIB)];
        let catalog = catalog_with(files)
            .with_facts(repository(), qwen2())
            .with_conversation_memory("qwen2.5-7b-instruct-q4_k_m.gguf", hungry());
        let on = |memory: u64| {
            let listed = list(
                &catalog,
                FakeSystemMemory::with_available(memory),
                &FakeModelDownloader::default(),
            );
            (listed.files[0].memory_fit, listed.files[0].verdict.clone())
        };

        // 4 GiB, 1 for the conversation, half of one for the buffers, and a
        // margin of 1.
        assert_eq!(on(13 * GIB / 2), (Some(MemoryFit::Fits), Verdict::Usable));
        assert_eq!(
            on(6 * GIB),
            (
                Some(MemoryFit::Tight),
                Verdict::UsableWithWarnings(vec![Warning::TightMemory])
            )
        );
        assert!(matches!(
            on(9 * GIB / 2),
            (
                Some(MemoryFit::TooLarge),
                Verdict::Unusable(Reason::TooLarge(Some(_)))
            )
        ));
    }

    #[test]
    fn the_model_suggested_has_room_for_a_useful_conversation_not_only_its_weights() {
        let files = vec![
            file("m-iq4_k_s.gguf", 4 * GIB),
            file("m-q4_k_m.gguf", 5 * GIB),
            file("m-q4_k_l.gguf", 6 * GIB),
        ];
        let catalog = catalog_with(files)
            .with_facts(repository(), qwen2())
            .with_conversation_memory("m-iq4_k_s.gguf", hungry());
        let on = |memory: u64| {
            let memory = FakeSystemMemory::with_available(memory);
            list(&catalog, memory, &FakeModelDownloader::default()).suggestion
        };

        // The weights, 1 GiB for the conversation, half of one for the
        // buffers, and a margin of 1.
        assert_eq!(
            on(15 * GIB / 2),
            Suggestion::Model("m-q4_k_m.gguf".to_owned())
        );
        // The weights alone would fit; "IQ4_K" is not judged.
        assert_eq!(
            on(17 * GIB / 2),
            Suggestion::Model("m-q4_k_l.gguf".to_owned())
        );
        assert_eq!(
            on(5 * GIB),
            Suggestion::NoneFits {
                wanted_bytes: 13 * GIB / 2
            }
        );
    }

    #[test]
    fn a_header_is_worth_reading_when_it_may_change_what_is_said_of_the_file() {
        let of = |name: &str, verdict: Verdict| {
            let format = if name.ends_with(".gguf") {
                ModelFormat::Gguf
            } else {
                ModelFormat::Safetensors
            };
            FileChoice {
                package: ModelPackage::new(format, vec![file(name, GIB)]).unwrap(),
                verdict,
                memory_fit: None,
                memory_needed: GIB,
                partial_bytes: 0,
            }
            .is_worth_checking()
        };
        let not_judged = || Verdict::NotJudged(vec![MissingFact::ChatTemplate]);
        let warned = |warning| Verdict::UsableWithWarnings(vec![warning]);

        assert!(of("m-Q4_K_M.gguf", not_judged()));
        assert!(of("m-UD-Q2_K_XL.gguf", warned(Warning::CoarseQuantization)));
        assert!(of(
            "m-UD-IQ1_S.gguf",
            warned(Warning::VeryCoarseQuantization)
        ));
        assert!(!of("m-Q4_K_M.gguf", Verdict::Usable));
        assert!(!of("m-Q4_K_M.gguf", warned(Warning::ReasoningModel)));
        assert!(!of(
            "m-UD-IQ1_S.gguf",
            Verdict::Unusable(Reason::MissingFiles(None))
        ));
        // It has no header of the kind.
        assert!(!of("model.safetensors", not_judged()));
    }

    /// A gated repository of one model, whose access is `access`.
    fn gated_with(access: Result<(), AccessRefusal>) -> FakeModelCatalog {
        let gated = RepositoryFacts {
            gated: true,
            ..qwen2()
        };
        catalog_with(vec![file("qwen-q4_k_m.gguf", 4 * GIB)])
            .with_facts(repository(), gated)
            .with_access(repository(), access)
    }

    #[test]
    fn a_gated_repository_the_user_may_not_read_is_refused_with_the_catalogue_s_reason() {
        let memory = FakeSystemMemory::with_available(16 * GIB);

        for refusal in [
            AccessRefusal::NoToken,
            AccessRefusal::TokenRefused,
            AccessRefusal::TermsNotAccepted,
        ] {
            let listed = list_with(
                &gated_with(Err(refusal)),
                &memory,
                &FakeModelDownloader::default(),
            );

            assert_eq!(
                listed,
                Err(CatalogError::AccessRefused(refusal).into()),
                "{refusal:?}"
            );
        }
    }

    #[test]
    fn a_gated_repository_that_let_the_user_in_lists_its_models_like_any_other() {
        let listed = list(
            &gated_with(Ok(())),
            FakeSystemMemory::with_available(16 * GIB),
            &FakeModelDownloader::default(),
        );

        assert_eq!(listed.files[0].verdict, Verdict::Usable);
    }

    #[test]
    fn a_catalogue_that_does_not_give_the_memory_leaves_a_plain_estimate() {
        let catalog = catalog_with(vec![file("small-q4_k_m.gguf", 4 * GIB)])
            .without_conversation_memory(CatalogError::TimedOut);

        let listed = list(
            &catalog,
            FakeSystemMemory::with_available(60 * GIB),
            &FakeModelDownloader::default(),
        );

        assert_eq!(
            listed.files[0].memory_needed,
            estimate_memory_needed(4 * GIB, &ConversationMemory::default())
        );
    }

    #[test]
    fn a_model_partly_downloaded_before_gives_the_bytes_of_all_its_files_on_disk() {
        let files = vec![
            small("config.json", 700),
            file("model.safetensors", 4_000),
            small("tokenizer.json", 2_000),
            small("tokenizer_config.json", 300),
        ];
        let catalog = catalog_with(files.clone());
        let on_disk = |file: &ModelFile| RemoteFile {
            repository: repository(),
            file: file.clone(),
        };
        let downloader = FakeModelDownloader::default()
            .with_partial_file(&on_disk(&files[1]), 4_000)
            .with_partial_file(&on_disk(&files[0]), 700)
            .with_partial_file(&on_disk(&files[2]), 500);

        let listed = list(&catalog, FakeSystemMemory::unknown(), &downloader);

        assert_eq!(listed.files[0].partial_bytes, 5_200);
    }

    #[test]
    fn a_split_model_is_one_choice_that_must_fit_with_all_its_parts() {
        let catalog = catalog_with(vec![
            file("Qwen2.5-7B-Instruct-Q4_K_M.gguf", 4 * GIB),
            file("Qwen2.5-7B-Instruct-F16-00002-of-00002.gguf", 7 * GIB),
            file("Qwen2.5-7B-Instruct-F16-00001-of-00002.gguf", 8 * GIB),
        ])
        .with_facts(repository(), qwen2());

        let listed = list(
            &catalog,
            FakeSystemMemory::with_available(12 * GIB),
            &FakeModelDownloader::default(),
        );

        assert_eq!(
            names(&listed),
            [
                "Qwen2.5-7B-Instruct-Q4_K_M.gguf",
                "Qwen2.5-7B-Instruct-F16-00001-of-00002.gguf"
            ]
        );
        let split = &listed.files[1];
        assert_eq!(split.package.size_bytes(), 15 * GIB);
        assert_eq!(split.memory_fit, Some(MemoryFit::TooLarge));
        assert!(matches!(
            split.verdict,
            Verdict::Unusable(Reason::TooLarge(Some(_)))
        ));
        assert_eq!(set_aside(&listed), []);
    }

    #[test]
    fn a_split_model_without_all_its_parts_is_set_aside_once_and_says_so() {
        let catalog = catalog_with(vec![
            file("Qwen2.5-7B-Instruct-Q4_K_M.gguf", 4 * GIB),
            file("Qwen2.5-7B-Instruct-F16-00001-of-00003.gguf", 8 * GIB),
            file("Qwen2.5-7B-Instruct-F16-00002-of-00003.gguf", 7 * GIB),
        ]);

        let listed = list(
            &catalog,
            FakeSystemMemory::unknown(),
            &FakeModelDownloader::default(),
        );

        assert_eq!(names(&listed), ["Qwen2.5-7B-Instruct-Q4_K_M.gguf"]);
        assert_eq!(
            set_aside(&listed),
            [(
                "Qwen2.5-7B-Instruct-F16-00001-of-00003.gguf",
                15 * GIB,
                &Verdict::Unusable(Reason::MissingFiles(None))
            )]
        );
    }

    #[test]
    fn the_files_that_go_with_a_model_are_set_aside_smallest_first() {
        let catalog = catalog_with(vec![
            file("Qwen3.8-Flash-Next-Q4_K_M.gguf", 40 * GIB),
            file("MTP/mtp-Qwen3.8-Flash-Next-Q4_K_M.gguf", 3 * GIB),
            file("mmproj-F16.gguf", GIB),
            file("dspark-Qwen3.8-Flash-Next-Q8_0.gguf", GIB),
            file("imatrix_unsloth.gguf", 1_000),
        ]);

        let listed = list(
            &catalog,
            FakeSystemMemory::unknown(),
            &FakeModelDownloader::default(),
        );

        assert_eq!(names(&listed), ["Qwen3.8-Flash-Next-Q4_K_M.gguf"]);
        let companion = &Verdict::Unusable(Reason::CompanionFile);
        assert_eq!(
            set_aside(&listed),
            [
                ("imatrix_unsloth.gguf", 1_000, companion),
                ("mmproj-F16.gguf", GIB, companion),
                ("dspark-Qwen3.8-Flash-Next-Q8_0.gguf", GIB, companion),
                ("MTP/mtp-Qwen3.8-Flash-Next-Q4_K_M.gguf", 3 * GIB, companion),
            ]
        );
    }

    #[test]
    fn safetensors_weights_without_their_other_files_are_set_aside() {
        let catalog = catalog_with(vec![file("model.safetensors", GIB)]);

        let listed = list(
            &catalog,
            FakeSystemMemory::unknown(),
            &FakeModelDownloader::default(),
        );

        assert!(listed.files.is_empty());
        assert_eq!(
            set_aside(&listed),
            [(
                "model.safetensors",
                GIB,
                &Verdict::Unusable(Reason::MissingFiles(Some("config.json".to_owned())))
            )]
        );
    }

    /// The name, weight and verdict of each file set aside.
    fn set_aside(listed: &RepositoryFiles) -> Vec<(&str, u64, &Verdict)> {
        listed
            .set_aside
            .iter()
            .map(|judgement| {
                let candidate = &judgement.candidate;
                (
                    candidate.name(),
                    candidate.weights_bytes(),
                    &judgement.verdict,
                )
            })
            .collect()
    }

    /// Facts of a Qwen2 model the engines run, in both formats.
    fn qwen2() -> RepositoryFacts {
        let facts = FormatFacts {
            architecture: Some("qwen2".to_owned()),
            chat_template: CatalogTemplate::Present(ChatTemplate::new("{{ messages }}")),
            ..FormatFacts::default()
        };
        RepositoryFacts {
            gguf: facts.clone(),
            safetensors: FormatFacts {
                architecture: Some("mamba".to_owned()),
                ..facts
            },
            ..RepositoryFacts::default()
        }
    }

    #[test]
    fn each_model_comes_with_its_verdict() {
        let mut files = mixed_repository();
        files.push(file("qwen2.5-7b-instruct.gguf", 9 * GIB));
        let catalog = catalog_with(files).with_facts(repository(), qwen2());

        let listed = list(
            &catalog,
            FakeSystemMemory::with_available(4 * GIB).out_of(20 * GIB),
            &FakeModelDownloader::default(),
        );

        let verdicts: Vec<_> = listed
            .files
            .iter()
            .map(|choice| (choice.package.name(), choice.verdict.clone()))
            .collect();
        let tight = Verdict::UsableWithWarnings(vec![Warning::TightMemory]);
        assert_eq!(
            verdicts,
            [
                ("qwen2.5-7b-instruct-q4_k_m.gguf", tight),
                // Its engine reads no Q8_0: only its header can tell.
                (
                    "qwen2.5-7b-instruct-q8_0.gguf",
                    Verdict::NotJudged(vec![MissingFact::TensorTypes])
                ),
                (
                    "qwen2.5-7b-instruct.gguf",
                    Verdict::NotJudged(vec![MissingFact::TensorTypes])
                ),
                (
                    "model.safetensors.index.json",
                    Verdict::Unusable(Reason::UnknownArchitecture("mamba".to_owned()))
                ),
            ]
        );
    }

    #[test]
    fn a_model_stored_in_wider_numbers_than_it_loads_in_needs_less_than_its_files() {
        // 16 GiB of F32 numbers, which the engine turns into F16.
        let files = vec![
            small("config.json", 700),
            file("model.safetensors", 16 * GIB),
            small("tokenizer.json", 2_000),
            small("tokenizer_config.json", 300),
        ];
        let mut facts = qwen2();
        facts.safetensors = FormatFacts {
            weight_count: Some(4 * GIB),
            ..facts.gguf.clone()
        };
        let catalog = catalog_with(files).with_facts(repository(), facts);

        let listed = list(
            &catalog,
            FakeSystemMemory::with_available(12 * GIB),
            &FakeModelDownloader::default(),
        );

        let choice = &listed.files[0];
        assert_eq!(
            choice.memory_needed,
            estimate_memory_needed(8 * GIB, &ConversationMemory::default())
        );
        assert_eq!(choice.memory_fit, Some(MemoryFit::Fits));
        assert_eq!(choice.verdict, Verdict::Usable);
        assert_eq!(choice.package.weights_bytes(), 16 * GIB);
    }

    #[test]
    fn no_header_is_read_to_list_the_files() {
        let catalog = catalog_with(mixed_repository());

        list(
            &catalog,
            FakeSystemMemory::unknown(),
            &FakeModelDownloader::default(),
        );

        assert!(catalog.headers_read().is_empty());
    }

    #[test]
    fn a_catalogue_that_does_not_give_the_facts_leaves_the_files_not_judged() {
        let catalog = catalog_with(vec![file("small-q4_k_m.gguf", GIB)])
            .without_facts(CatalogError::TimedOut);

        let listed = list(
            &catalog,
            FakeSystemMemory::unknown(),
            &FakeModelDownloader::default(),
        );

        assert_eq!(
            listed.files[0].verdict,
            Verdict::NotJudged(vec![MissingFact::Architecture, MissingFact::ChatTemplate])
        );
    }

    #[test]
    fn a_repository_whose_only_whole_file_is_a_projector_offers_its_split_model() {
        // The four Qwen3.8-Flash-Next repositories: every quantization is
        // split, and the projector looked like the model.
        let catalog = catalog_with(vec![
            file("Q2_0/Qwen3.8-Flash-Next-Q2_0-00001-of-00002.gguf", 40 * GIB),
            file("Q2_0/Qwen3.8-Flash-Next-Q2_0-00002-of-00002.gguf", 30 * GIB),
            file("mmproj-BF16.gguf", GIB),
        ]);

        let listed = list(
            &catalog,
            FakeSystemMemory::unknown(),
            &FakeModelDownloader::default(),
        );

        assert_eq!(
            names(&listed),
            ["Q2_0/Qwen3.8-Flash-Next-Q2_0-00001-of-00002.gguf"]
        );
    }

    #[test]
    fn an_unknown_repository_is_not_found() {
        let catalog = FakeModelCatalog::default();

        assert_eq!(
            list_with(
                &catalog,
                &FakeSystemMemory::unknown(),
                &FakeModelDownloader::default(),
            ),
            Err(ApplicationError::Catalog(CatalogError::RepositoryNotFound))
        );
    }
}
