use libria_domain::{
    Candidate, ChatTemplate, Judgement, ModelFacts, ModelFile, TemplateFact, judge,
};

use crate::ports::{EngineDescription, SystemMemory};

/// What the catalogue says of a repository in one format, besides its
/// files: the facts its models share.
///
/// The fields are public because it is plain data: no rule links them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepositoryFacts {
    /// The architecture of its models in that format, when the catalogue
    /// names it.
    pub architecture: Option<String>,
    /// What the catalogue says of their chat template.
    pub chat_template: CatalogTemplate,
    /// The types of numbers their weights hold, when the catalogue says.
    pub tensor_types: Option<Vec<String>>,
    /// The method their safetensors weights are compressed by, if any.
    pub quantization_method: Option<String>,
    /// Whether the repository asks users to accept terms or to be approved
    /// before downloading.
    pub gated: bool,
}

/// What the catalogue says of a chat template.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CatalogTemplate {
    /// It says nothing of it.
    Unknown,
    /// It says there is none.
    Absent,
    /// It gives this one.
    Present(ChatTemplate),
}

/// Use case: judges whether LibrIA can run each model of a repository in
/// the format `engine` runs, before anything is downloaded: each
/// candidate its `files` hold in that format (see
/// [`Candidate::in_repository`]), with the facts the catalogue gives,
/// the chat template tried by the engine once for all of them, and the
/// memory `memory` says. In the order the candidates are listed;
/// [`Judgement::best`] picks the one to report.
pub fn judge_repository(
    engine: &dyn EngineDescription,
    memory: &dyn SystemMemory,
    files: &[ModelFile],
    facts: &RepositoryFacts,
) -> Vec<Judgement> {
    let abilities = engine.abilities();
    let chat_template = template_fact(engine, &facts.chat_template);
    let available_memory = memory.available_bytes();
    Candidate::in_repository(files)
        .into_iter()
        .filter(|candidate| candidate.format() == abilities.format)
        .map(|candidate| {
            let model = ModelFacts {
                candidate,
                architecture: facts.architecture.clone(),
                chat_template,
                tensor_types: facts.tensor_types.clone(),
                quantization_method: facts.quantization_method.clone(),
                gated: facts.gated,
                available_memory,
            };
            Judgement {
                verdict: judge(&model, &abilities),
                candidate: model.candidate,
            }
        })
        .collect()
}

/// What is known of a template the catalogue speaks of, once `engine` has
/// tried it.
fn template_fact(engine: &dyn EngineDescription, template: &CatalogTemplate) -> TemplateFact {
    match template {
        CatalogTemplate::Unknown => TemplateFact::Unknown,
        CatalogTemplate::Absent => TemplateFact::Absent,
        CatalogTemplate::Present(template) if engine.accepts_chat_template(template) => {
            TemplateFact::Accepted {
                reasoning: template.writes_reasoning(),
            }
        }
        CatalogTemplate::Present(_) => TemplateFact::Refused,
    }
}

#[cfg(test)]
mod tests {
    use libria_domain::{
        EngineAbilities, MemoryShortage, MissingFact, ModelFormat, Reason, Sha256, Verdict, Warning,
    };

    use super::*;
    use crate::fakes::{FakeEngineDescription, FakeSystemMemory};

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
            tensor_types: vec!["Q4_K".to_owned()],
            tensor_type_numbers: vec![12],
            quantization_methods: Vec::new(),
        })
    }

    fn qwen() -> RepositoryFacts {
        RepositoryFacts {
            architecture: Some("qwen2".to_owned()),
            chat_template: CatalogTemplate::Present(ChatTemplate::new(CHATML)),
            tensor_types: None,
            quantization_method: None,
            gated: false,
        }
    }

    fn verdicts(judgements: &[Judgement]) -> Vec<(&str, &Verdict)> {
        judgements
            .iter()
            .map(|judgement| (judgement.candidate.name(), &judgement.verdict))
            .collect()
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
    fn the_engine_tries_the_chat_template() {
        let refusing = llama().refusing(CHATML);
        let files = [file("qwen-Q4_K_M.gguf", 4 * GIB)];
        let memory = FakeSystemMemory::with_available(16 * GIB);

        let refused = judge_repository(&refusing, &memory, &files, &qwen());
        let reasoning = judge_repository(
            &llama(),
            &memory,
            &files,
            &RepositoryFacts {
                chat_template: CatalogTemplate::Present(ChatTemplate::new(REASONING)),
                ..qwen()
            },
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
        let silent = RepositoryFacts {
            architecture: None,
            chat_template: CatalogTemplate::Unknown,
            ..qwen()
        };
        let base = RepositoryFacts {
            chat_template: CatalogTemplate::Absent,
            ..qwen()
        };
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
        let gated = RepositoryFacts {
            gated: true,
            ..qwen()
        };
        let unknown_type = RepositoryFacts {
            tensor_types: Some(vec!["Q4_K".to_owned(), "Q1_9".to_owned()]),
            ..qwen()
        };
        let memory = FakeSystemMemory::with_available(16 * GIB);

        assert_eq!(
            judge_repository(&llama(), &memory, &files, &gated)[0].verdict,
            Verdict::Unusable(Reason::Gated)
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
}
