use libria_domain::{
    Access, Candidate, CatalogTemplate, ConversationMemory, FileHeader, HeaderFacts, Judgement,
    MissingFact, ModelFacts, ModelFile, ModelFormat, Quality, Reason, RemoteFile, RemoteModel,
    RemotePackage, RepositoryFacts, TemplateFact, Verdict, judge, judge_header,
};

use crate::ports::{EngineDescription, SystemMemory};

/// The engines LibrIA runs models with, one for each format.
///
/// The fields are public because it is plain data: no rule links them.
#[derive(Clone, Copy)]
pub struct EngineDescriptions<'a> {
    /// The one of GGUF models.
    pub gguf: &'a dyn EngineDescription,
    /// The one of safetensors models.
    pub safetensors: &'a dyn EngineDescription,
}

impl<'a> EngineDescriptions<'a> {
    /// The engine that runs models in `format`.
    pub fn of(&self, format: ModelFormat) -> &'a dyn EngineDescription {
        match format {
            ModelFormat::Gguf => self.gguf,
            ModelFormat::Safetensors => self.safetensors,
        }
    }
}

/// Use case: judges whether LibrIA can run each model of a repository in
/// the format `engine` runs, before anything is downloaded: each
/// candidate its `files` hold in that format (see
/// [`Candidate::in_repository`]), with the facts the catalogue gives,
/// the chat template tried by the engine once for all of them, and the
/// memory `memory` says, beside which a conversation takes `conversation`.
/// Whether the user may download them is `access`: the facts only say
/// whether the repository is gated. In the order the candidates are listed;
/// [`Judgement::best`] picks the one to report.
pub fn judge_repository(
    engine: &dyn EngineDescription,
    memory: &dyn SystemMemory,
    files: &[ModelFile],
    facts: &RepositoryFacts,
    access: Access,
    conversation: ConversationMemory,
) -> Vec<Judgement> {
    let candidates = Candidate::in_repository(files);
    judge_candidates(
        engine,
        Some(memory),
        candidates,
        facts,
        access,
        conversation,
    )
}

/// What a search tells of a repository's models in one format.
///
/// The fields are public because it is plain data: no rule links them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FoundModels {
    /// Their architecture, when the catalogue names it: not the one of a
    /// companion it read in their place.
    pub architecture: Option<String>,
    /// The verdict on the best of them: what opening the repository leads
    /// to.
    pub verdict: Verdict,
}

/// Use case: judges the models of `repository`, as a search found it, in
/// the format `engine` runs. The search gives the names of the files and
/// not their sizes, so the memory is not looked at. Nor does it tell whether
/// a gated repository lets the user in: without a token (`has_token`) it does
/// not, with one that is not known until the repository is opened.
pub fn judge_found(
    engine: &dyn EngineDescription,
    repository: &RemoteModel,
    has_token: bool,
) -> FoundModels {
    let access = Access::before_asking(repository.facts.gated, has_token);
    let abilities = engine.abilities();
    let candidates: Vec<Candidate> = Candidate::named(&repository.file_names)
        .into_iter()
        .filter(|candidate| candidate.format() == abilities.format)
        .collect();
    let architecture = repository
        .facts
        .of(abilities.format)
        .of_models_among(&candidates, &abilities)
        .architecture;
    let unknown = ConversationMemory::default();
    let judgements = judge_candidates(engine, None, candidates, &repository.facts, access, unknown);
    let verdict = match Judgement::best(&judgements) {
        Some(judgement) => judgement.verdict.clone(),
        None if repository.facts.gated => without_a_model(access),
        None if repository.file_names.is_empty() => Verdict::NotJudged(vec![MissingFact::Files]),
        None => Verdict::Unusable(Reason::MissingFiles(None)),
    };
    FoundModels {
        architecture,
        verdict,
    }
}

/// The verdict on a gated repository found without a model file: its access
/// is what the user can do something about.
fn without_a_model(access: Access) -> Verdict {
    match access {
        Access::Refused(refusal) => Verdict::Unusable(Reason::AccessRefused(refusal)),
        Access::NotChecked | Access::Granted => Verdict::NotJudged(vec![MissingFact::Access]),
    }
}

/// Judges those of `candidates` in the format `engine` runs, which share
/// `facts`, their `access` and what a conversation takes; without a
/// `memory`, their size is not looked at.
fn judge_candidates(
    engine: &dyn EngineDescription,
    memory: Option<&dyn SystemMemory>,
    candidates: Vec<Candidate>,
    facts: &RepositoryFacts,
    access: Access,
    conversation: ConversationMemory,
) -> Vec<Judgement> {
    let abilities = engine.abilities();
    let candidates: Vec<Candidate> = candidates
        .into_iter()
        .filter(|candidate| candidate.format() == abilities.format)
        .collect();
    if candidates.is_empty() {
        // Trying the template may cost a little.
        return Vec::new();
    }
    let of_format = facts
        .of(abilities.format)
        .of_models_among(&candidates, &abilities);
    let chat_template = template_fact(engine, &of_format.chat_template);
    let total_memory = memory.and_then(SystemMemory::total_bytes);
    let available_memory = memory.and_then(SystemMemory::available_bytes);
    candidates
        .into_iter()
        .map(|candidate| {
            let model = ModelFacts {
                candidate,
                architecture: of_format.architecture.clone(),
                network_class: of_format.network_class.clone(),
                chat_template,
                tensor_types: of_format.tensor_types.clone(),
                quality: None,
                quantization_method: of_format.quantization_method.clone(),
                weight_count: of_format.weight_count,
                access,
                conversation,
                total_memory,
                available_memory,
            };
            Judgement {
                verdict: judge(&model, &abilities),
                candidate: model.candidate,
            }
        })
        .collect()
}

/// Judges a GGUF file by its own header, once its first bytes are read,
/// from the catalogue or as it is downloaded: with the engine that would
/// run it, on this machine.
///
/// The fields are public because it is plain data: no rule links them.
#[derive(Clone, Copy)]
pub struct FileJudge<'a> {
    /// The engine of GGUF models.
    pub engine: &'a dyn EngineDescription,
    /// The memory of this machine.
    pub memory: &'a dyn SystemMemory,
}

/// What the headers of a GGUF model tell of it.
///
/// The fields are public because it is plain data: no rule links them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JudgedPackage {
    /// Whether LibrIA can run it.
    pub verdict: Verdict,
    /// How much of the model's precision its weights keep, by the bits they
    /// really take, or as its name says when the headers do not tell.
    pub quality: Option<Quality>,
}

impl FileJudge<'_> {
    /// The verdict on `candidate`, whose file of `file_bytes` bytes starts
    /// with `header`.
    pub fn verdict(&self, candidate: &Candidate, header: &FileHeader, file_bytes: u64) -> Verdict {
        match header {
            FileHeader::Read(header) => {
                let facts = self.facts_in(candidate, header);
                judge_header(&facts, header, file_bytes, &self.engine.abilities())
            }
            FileHeader::Damaged => Verdict::Unusable(Reason::DamagedFile),
        }
    }

    /// What `header`, that of `candidate`'s file, says of it, once the
    /// engine has tried its chat template.
    fn facts_in(&self, candidate: &Candidate, header: &HeaderFacts) -> ModelFacts {
        ModelFacts {
            candidate: candidate.clone(),
            architecture: header.architecture.clone(),
            // A GGUF file names none, and its engine keeps its weights as
            // they are stored.
            network_class: None,
            weight_count: None,
            chat_template: match &header.chat_template {
                Some(template) => {
                    template_fact(self.engine, &CatalogTemplate::Present(template.clone()))
                }
                None => TemplateFact::Absent,
            },
            tensor_types: None,
            quality: None,
            quantization_method: None,
            // Whoever reads the file was given access to it.
            access: Access::Granted,
            conversation: header.conversation,
            total_memory: self.memory.total_bytes(),
            available_memory: self.memory.available_bytes(),
        }
    }

    /// What the headers of the GGUF model `package` tell, those that
    /// `read_header` gives for its files; `None` when that of its main file
    /// is `None`, too long to read.
    ///
    /// The first part of a split model speaks for it, and each of the others
    /// may refuse it, for the weights of its own it holds; one whose header
    /// is too long to read refuses nothing. Nothing more is read once the
    /// model is refused. Its quality is that of the weights of all its parts
    /// together, or what its name says when one could not be read.
    pub fn judge_package<E>(
        &self,
        package: &RemotePackage,
        mut read_header: impl FnMut(&RemoteFile) -> Result<Option<FileHeader>, E>,
    ) -> Result<Option<JudgedPackage>, E> {
        let candidate = Candidate::of_package(&package.package);
        let refused = |reason| JudgedPackage {
            verdict: Verdict::Unusable(reason),
            quality: candidate.quality(),
        };
        let mut files = package.files();
        let Some(main_file) = files.next() else {
            return Ok(None);
        };
        let mut header = match read_header(&main_file)? {
            None => return Ok(None),
            Some(FileHeader::Damaged) => return Ok(Some(refused(Reason::DamagedFile))),
            Some(FileHeader::Read(header)) => header,
        };
        let facts = self.facts_in(&candidate, &header);
        let judge = |header: &HeaderFacts| {
            let file_bytes = main_file.file.size_bytes();
            judge_header(&facts, header, file_bytes, &self.engine.abilities())
        };
        if let Verdict::Unusable(reason) = judge(&header) {
            return Ok(Some(refused(reason)));
        }

        let mut weights = Some(header.layer_weights);
        for part in files {
            let part_header = read_header(&part)?;
            if let Some(header) = &part_header
                && let Some(reason) = self.part_refusal(header, part.file.size_bytes())
            {
                return Ok(Some(refused(reason)));
            }
            weights = match (weights, part_header) {
                (Some(weights), Some(FileHeader::Read(part))) => {
                    Some(weights.and(part.layer_weights))
                }
                _ => None,
            };
        }
        header.layer_weights = weights.unwrap_or_default();
        Ok(Some(JudgedPackage {
            verdict: judge(&header),
            quality: header
                .layer_weights
                .quality()
                .or_else(|| candidate.quality()),
        }))
    }

    /// Why a later part of a split model, a file of `file_bytes` bytes that
    /// starts with `header`, cannot be read, if its header proves it: the
    /// first part answers for the rest.
    pub(crate) fn part_refusal(&self, header: &FileHeader, file_bytes: u64) -> Option<Reason> {
        match header {
            FileHeader::Read(header) => header.part_refusal(&self.engine.abilities(), file_bytes),
            FileHeader::Damaged => Some(Reason::DamagedFile),
        }
    }
}

/// What is known of a template the catalogue or a header speaks of, once
/// `engine` has tried it.
fn template_fact(engine: &dyn EngineDescription, template: &CatalogTemplate) -> TemplateFact {
    match template {
        CatalogTemplate::Unknown => TemplateFact::Unknown,
        CatalogTemplate::Absent => TemplateFact::Absent,
        CatalogTemplate::Present(template) => match engine.accepts_chat_template(template) {
            Some(true) => TemplateFact::Accepted {
                reasoning: template.writes_reasoning(),
            },
            Some(false) => TemplateFact::Refused,
            None => TemplateFact::Unknown,
        },
    }
}

#[cfg(test)]
mod tests {
    use libria_domain::{
        AccessRefusal, ChatTemplate, EngineAbilities, FormatFacts, HeaderFacts, MemoryShortage,
        MissingFact, ModelFormat, Reason, RepositoryId, Sha256, Warning,
    };

    use super::*;
    use crate::fakes::{FakeEngineDescription, FakeSystemMemory, gguf_chat_header};

    const GIB: u64 = 1024 * 1024 * 1024;

    const CHATML: &str =
        "{% for message in messages %}<|im_start|>{{ message.content }}{% endfor %}";
    const REASONING: &str =
        "{% for message in messages %}<|im_start|>{{ message.content }}{% endfor %}<think>";

    fn file(name: &str, size_bytes: u64) -> ModelFile {
        ModelFile::new(
            name,
            size_bytes,
            Sha256::from_hex(&"ab".repeat(32)).unwrap(),
        )
        .unwrap()
    }

    fn llama() -> FakeEngineDescription {
        FakeEngineDescription::new(EngineAbilities {
            format: ModelFormat::Gguf,
            engine: "llama.cpp".to_owned(),
            chat_architectures: vec!["qwen2".to_owned(), "qwen35".to_owned()],
            not_chat_architectures: vec!["clip".to_owned()],
            network_classes: Vec::new(),
            tensor_types: vec!["Q4_K".to_owned(), "Q8_0".to_owned()],
            tensor_type_numbers: vec![12],
            quantization_methods: Vec::new(),
            loaded_number_bytes: None,
            loaded_number_bytes_of: Vec::new(),
        })
    }

    /// What the catalogue says of a Qwen2 model in GGUF files.
    fn qwen_facts() -> FormatFacts {
        FormatFacts {
            architecture: Some("qwen2".to_owned()),
            chat_template: CatalogTemplate::Present(ChatTemplate::new(CHATML)),
            ..FormatFacts::default()
        }
    }

    /// A repository whose GGUF models `gguf` describes.
    fn holding(gguf: FormatFacts) -> RepositoryFacts {
        RepositoryFacts {
            gguf,
            ..RepositoryFacts::default()
        }
    }

    fn qwen() -> RepositoryFacts {
        holding(qwen_facts())
    }

    fn verdicts(judgements: &[Judgement]) -> Vec<(&str, &Verdict)> {
        judgements
            .iter()
            .map(|judgement| (judgement.candidate.name(), &judgement.verdict))
            .collect()
    }

    /// Judges `files`, of models of which it is not known what a
    /// conversation takes.
    fn judge_repository(
        engine: &dyn EngineDescription,
        memory: &dyn SystemMemory,
        files: &[ModelFile],
        facts: &RepositoryFacts,
    ) -> Vec<Judgement> {
        let conversation = ConversationMemory::default();
        super::judge_repository(engine, memory, files, facts, Access::Granted, conversation)
    }

    #[test]
    fn what_a_conversation_takes_counts_in_the_verdict() {
        // 1 GiB for the shortest conversation, beside 4 GiB.
        let hungry = ConversationMemory {
            bytes_per_token: Some(64 * 1_024),
            trained_context: Some(131_072),
        };
        let verdict = |memory: u64| {
            let files = [file("qwen-Q4_K_M.gguf", 4 * GIB)];
            let memory = FakeSystemMemory::with_available(memory);
            let judged = super::judge_repository(
                &llama(),
                &memory,
                &files,
                &qwen(),
                Access::Granted,
                hungry,
            );
            judged[0].verdict.clone()
        };

        assert_eq!(verdict(16 * GIB), Verdict::Usable);
        assert!(matches!(
            verdict(9 * GIB / 2),
            Verdict::Unusable(Reason::TooLarge(Some(MemoryShortage {
                needed_bytes,
                ..
            }))) if needed_bytes == 5 * GIB
        ));
    }

    #[test]
    fn each_model_of_the_engine_s_format_is_judged_in_the_order_listed() {
        let files = [
            file("config.json", 600),
            file("qwen-Q4_K_M.gguf", 4 * GIB),
            file("mmproj-F16.gguf", GIB),
            file("model.safetensors", 15 * GIB),
            file("qwen-Q8_0.gguf", 8 * GIB),
        ];

        let judgements = judge_repository(
            &llama(),
            &FakeSystemMemory::with_available(16 * GIB),
            &files,
            &qwen(),
        );

        assert_eq!(
            verdicts(&judgements),
            [
                ("qwen-Q4_K_M.gguf", &Verdict::Usable),
                ("mmproj-F16.gguf", &Verdict::Unusable(Reason::CompanionFile)),
                ("qwen-Q8_0.gguf", &Verdict::Usable),
            ]
        );
    }

    #[test]
    fn a_safetensors_model_is_judged_by_its_class_and_by_the_memory_it_takes_loaded() {
        let candle = FakeEngineDescription::new(EngineAbilities {
            format: ModelFormat::Safetensors,
            network_classes: vec!["Qwen2ForCausalLM".to_owned()],
            loaded_number_bytes: Some(2),
            ..llama().abilities()
        });
        let files = [
            file("config.json", 600),
            file("model.safetensors", 16 * GIB),
            file("tokenizer.json", 7_000),
            file("tokenizer_config.json", 7_000),
        ];
        // 16 GiB of F32 numbers, on a machine with 12.
        let verdict = |class: &str| {
            let facts = RepositoryFacts {
                safetensors: FormatFacts {
                    network_class: Some(class.to_owned()),
                    weight_count: Some(4 * GIB),
                    ..qwen_facts()
                },
                ..RepositoryFacts::default()
            };
            let memory = FakeSystemMemory::with_available(12 * GIB);
            judge_repository(&candle, &memory, &files, &facts)[0]
                .verdict
                .clone()
        };

        assert_eq!(verdict("Qwen2ForCausalLM"), Verdict::Usable);
        assert_eq!(
            verdict("Qwen2ForRewardModel"),
            Verdict::Unusable(Reason::UnknownArchitecture(
                "Qwen2ForRewardModel".to_owned()
            ))
        );
    }

    #[test]
    fn the_engine_tries_the_chat_template() {
        let refusing = llama().refusing(CHATML);
        let files = [file("qwen-Q4_K_M.gguf", 4 * GIB)];
        let memory = FakeSystemMemory::with_available(16 * GIB);

        let refused = judge_repository(&refusing, &memory, &files, &qwen());
        let reasoning = judge_repository(
            &llama(),
            &memory,
            &files,
            &holding(FormatFacts {
                chat_template: CatalogTemplate::Present(ChatTemplate::new(REASONING)),
                ..qwen_facts()
            }),
        );

        assert_eq!(
            refused[0].verdict,
            Verdict::Unusable(Reason::UnsupportedChatTemplate)
        );
        assert_eq!(
            reasoning[0].verdict,
            Verdict::UsableWithWarnings(vec![Warning::ReasoningModel])
        );
    }

    #[test]
    fn what_the_catalogue_does_not_say_is_not_known() {
        let files = [file("qwen-Q4_K_M.gguf", 4 * GIB)];
        let silent = RepositoryFacts::default();
        let base = holding(FormatFacts {
            chat_template: CatalogTemplate::Absent,
            ..qwen_facts()
        });
        let memory = FakeSystemMemory::with_available(16 * GIB);

        assert_eq!(
            judge_repository(&llama(), &memory, &files, &silent)[0].verdict,
            Verdict::NotJudged(vec![MissingFact::Architecture, MissingFact::ChatTemplate])
        );
        assert_eq!(
            judge_repository(&llama(), &memory, &files, &base)[0].verdict,
            Verdict::Unusable(Reason::NoChatTemplate)
        );
    }

    #[test]
    fn the_shared_facts_and_the_memory_reach_every_verdict() {
        let files = [file("qwen-Q4_K_M.gguf", 4 * GIB)];
        let unknown_type = holding(FormatFacts {
            tensor_types: Some(vec!["Q4_K".to_owned(), "Q1_9".to_owned()]),
            ..qwen_facts()
        });
        let memory = FakeSystemMemory::with_available(16 * GIB);

        let refusal = AccessRefusal::TermsNotAccepted;
        let refused = super::judge_repository(
            &llama(),
            &memory,
            &files,
            &qwen(),
            Access::Refused(refusal),
            ConversationMemory::default(),
        );
        assert_eq!(
            refused[0].verdict,
            Verdict::Unusable(Reason::AccessRefused(refusal))
        );
        assert_eq!(
            judge_repository(&llama(), &memory, &files, &unknown_type)[0].verdict,
            Verdict::Unusable(Reason::UnknownTensorType("Q1_9".to_owned()))
        );
        let memory = FakeSystemMemory::with_available(GIB);
        assert!(matches!(
            judge_repository(&llama(), &memory, &files, &qwen())[0].verdict,
            Verdict::Unusable(Reason::TooLarge(Some(MemoryShortage {
                available_bytes: GIB,
                ..
            })))
        ));
        assert_eq!(
            judge_repository(&llama(), &FakeSystemMemory::unknown(), &files, &qwen())[0].verdict,
            Verdict::Usable
        );
    }

    #[test]
    fn a_repository_without_a_model_in_the_engine_s_format_has_no_judgement() {
        let files = [file("model.safetensors", GIB), file("README.md", 4_000)];

        let judgements = judge_repository(
            &llama(),
            &FakeSystemMemory::with_available(16 * GIB),
            &files,
            &qwen(),
        );

        assert!(judgements.is_empty());
    }

    #[test]
    fn a_template_the_engine_cannot_try_is_not_known_rather_than_refused() {
        // No engine is installed, for example.
        let files = [file("qwen-Q4_K_M.gguf", 4 * GIB)];

        let judged = judge_repository(
            &llama().unable_to_try_templates(),
            &FakeSystemMemory::with_available(16 * GIB),
            &files,
            &qwen(),
        );

        assert_eq!(
            judged[0].verdict,
            Verdict::NotJudged(vec![MissingFact::ChatTemplate])
        );
    }

    /// The verdict on `repository`, as a search found it.
    fn verdict_found(repository: &RemoteModel) -> Verdict {
        judge_found(&llama(), repository, false).verdict
    }

    /// A repository a search found, holding `names`, whose GGUF models
    /// `gguf` describes.
    fn found(names: &[&str], gguf: FormatFacts) -> RemoteModel {
        RemoteModel {
            repository: RepositoryId::new("Qwen/Qwen2.5-7B-Instruct-GGUF").unwrap(),
            licence: None,
            downloads: 0,
            formats: vec![ModelFormat::Gguf],
            file_names: names.iter().map(|name| (*name).to_owned()).collect(),
            facts: holding(gguf),
        }
    }

    #[test]
    fn a_repository_found_is_judged_by_its_best_file_from_their_names() {
        let mixed = found(
            &["README.md", "mmproj-F16.gguf", "qwen-Q4_K_M.gguf"],
            qwen_facts(),
        );
        let split = found(
            &[
                "mmproj-F16.gguf",
                "qwen-Q4_K_M-00001-of-00002.gguf",
                "qwen-Q4_K_M-00002-of-00002.gguf",
            ],
            qwen_facts(),
        );
        let unknown = found(
            &["m-Q4_K_M.gguf"],
            FormatFacts {
                architecture: Some("lfm9".to_owned()),
                ..qwen_facts()
            },
        );

        assert_eq!(verdict_found(&mixed), Verdict::Usable);
        assert_eq!(verdict_found(&split), Verdict::Usable);
        assert_eq!(
            verdict_found(&unknown),
            Verdict::Unusable(Reason::UnknownArchitecture("lfm9".to_owned()))
        );
    }

    #[test]
    fn a_companion_the_catalogue_read_instead_of_a_model_condemns_none() {
        // Its architecture is the model's, and it has no chat template.
        let adapter = FormatFacts {
            chat_template: CatalogTemplate::Absent,
            described_bytes: Some(700),
            ..qwen_facts()
        };
        let not_judged =
            Verdict::NotJudged(vec![MissingFact::Architecture, MissingFact::ChatTemplate]);

        let opened = judge_repository(
            &llama(),
            &FakeSystemMemory::with_available(16 * GIB),
            &[
                file("qwen-Q4_K_M.gguf", 4 * GIB),
                file("qwen-LoRA.gguf", 700),
            ],
            &holding(adapter.clone()),
        );

        assert_eq!(opened[0].verdict, not_judged);
        assert_eq!(
            verdict_found(&found(&["qwen-Q4_K_M.gguf", "qwen-LoRA.gguf"], adapter)),
            not_judged
        );
    }

    #[test]
    fn a_draft_the_catalogue_read_instead_of_a_model_condemns_none_even_with_a_template() {
        // A draft carries its model's template; its architecture chats with
        // no engine.
        let draft = FormatFacts {
            architecture: Some("clip".to_owned()),
            described_bytes: Some(700),
            ..qwen_facts()
        };

        assert_eq!(
            verdict_found(&found(
                &["qwen-Q4_K_M.gguf", "qwen-DFlash.gguf"],
                draft.clone()
            )),
            Verdict::NotJudged(vec![MissingFact::Architecture, MissingFact::ChatTemplate])
        );
        assert_eq!(
            verdict_found(&found(&["qwen-Q4_K_M.gguf"], draft)),
            Verdict::Unusable(Reason::NotChatModel("clip".to_owned()))
        );
    }

    #[test]
    fn the_architecture_found_is_the_models_and_not_their_companion_s() {
        let draft = FormatFacts {
            architecture: Some("clip".to_owned()),
            described_bytes: Some(700),
            ..qwen_facts()
        };
        let architecture =
            |names: &[&str], facts| judge_found(&llama(), &found(names, facts), false).architecture;

        assert_eq!(
            architecture(&["qwen-Q4_K_M.gguf"], qwen_facts()).as_deref(),
            Some("qwen2")
        );
        assert_eq!(
            architecture(&["qwen-Q4_K_M.gguf", "qwen-DFlash.gguf"], draft.clone()),
            None
        );
        assert_eq!(
            architecture(&["qwen-Q4_K_M.gguf"], draft).as_deref(),
            Some("clip")
        );
    }

    #[test]
    fn a_repository_found_without_a_model_file_lacks_it_or_is_not_judged() {
        let no_model = found(&["README.md"], qwen_facts());
        let silent = found(&[], qwen_facts());

        assert_eq!(
            verdict_found(&no_model),
            Verdict::Unusable(Reason::MissingFiles(None))
        );
        assert_eq!(
            verdict_found(&silent),
            Verdict::NotJudged(vec![MissingFact::Files])
        );
    }

    #[test]
    fn a_gated_repository_found_lacks_a_token_or_is_to_be_opened_to_know() {
        let mut gated = found(&["qwen-Q4_K_M.gguf"], qwen_facts());
        gated.facts.gated = true;
        let mut without_files = found(&[], qwen_facts());
        without_files.facts.gated = true;

        for repository in [&gated, &without_files] {
            assert_eq!(
                judge_found(&llama(), repository, false).verdict,
                Verdict::Unusable(Reason::AccessRefused(AccessRefusal::NoToken))
            );
            assert_eq!(
                judge_found(&llama(), repository, true).verdict,
                Verdict::NotJudged(vec![MissingFact::Access])
            );
        }
        // What LibrIA could not run anyway says so first, token or not.
        let mut mamba = found(&["mamba-Q4_K_M.gguf"], qwen_facts());
        mamba.facts.gguf.architecture = Some("mamba".to_owned());
        mamba.facts.gated = true;
        assert_eq!(
            judge_found(&llama(), &mamba, true).verdict,
            Verdict::Unusable(Reason::UnknownArchitecture("mamba".to_owned()))
        );
    }

    /// The header of a Qwen2 chat model.
    fn header() -> HeaderFacts {
        HeaderFacts {
            tensor_types: vec![12],
            chat_template: Some(ChatTemplate::new(CHATML)),
            ..gguf_chat_header()
        }
    }

    /// The verdict on a file of 4 GiB whose first bytes are `header`, on a
    /// machine of 16 GiB.
    fn read(engine: &FakeEngineDescription, header: FileHeader) -> Verdict {
        let candidate = Candidate::in_repository(&[file("model.gguf", 4 * GIB)]).remove(0);
        let judge = FileJudge {
            engine,
            memory: &FakeSystemMemory::with_available(16 * GIB),
        };
        judge.verdict(&candidate, &header, 4 * GIB)
    }

    #[test]
    fn a_file_is_judged_by_its_header_and_the_template_in_it() {
        let exotic = HeaderFacts {
            tensor_types: vec![12, 145],
            ..header()
        };
        let reasoning = HeaderFacts {
            chat_template: Some(ChatTemplate::new(REASONING)),
            ..header()
        };

        assert_eq!(read(&llama(), FileHeader::Read(header())), Verdict::Usable);
        assert_eq!(
            read(&llama(), FileHeader::Read(exotic)),
            Verdict::Unusable(Reason::UnknownTensorType("145".to_owned()))
        );
        assert_eq!(
            read(&llama(), FileHeader::Read(reasoning)),
            Verdict::UsableWithWarnings(vec![Warning::ReasoningModel])
        );
        assert_eq!(
            read(&llama().refusing(CHATML), FileHeader::Read(header())),
            Verdict::Unusable(Reason::UnsupportedChatTemplate)
        );
        assert_eq!(
            read(&llama(), FileHeader::Damaged),
            Verdict::Unusable(Reason::DamagedFile)
        );
    }
}
