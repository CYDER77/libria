use crate::{
    Candidate, CandidateForm, ChatTemplate, DomainError, EngineAbilities, ModelFormat, Reason,
};

/// Identifies a repository of the model catalogue, as "owner/name"
/// ("Qwen/Qwen2.5-7B-Instruct-GGUF"): the person or organisation that
/// publishes it, then the repository's name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepositoryId(String);

impl RepositoryId {
    /// The repository `id`, or [`DomainError::InvalidRepositoryId`] when
    /// it is not an owner and a name, both non-empty and without spaces,
    /// joined by one slash.
    pub fn new(id: &str) -> Result<Self, DomainError> {
        let well_formed = match id.split_once('/') {
            Some((owner, name)) => is_id_part(owner) && is_id_part(name),
            None => false,
        };
        if !well_formed {
            return Err(DomainError::InvalidRepositoryId);
        }
        Ok(Self(id.to_owned()))
    }

    /// The id as written, "owner/name".
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Who publishes the repository: the part before the slash.
    pub fn owner(&self) -> &str {
        // `new` made sure there is a slash; the fallback is never used.
        self.0.split_once('/').map_or("", |(owner, _)| owner)
    }

    /// The repository's own name: the part after the slash.
    pub fn name(&self) -> &str {
        // `new` made sure there is a slash; the fallback is never used.
        self.0.split_once('/').map_or("", |(_, name)| name)
    }
}

/// Whether `part` can be the owner or the name of a repository id: not
/// empty, with no slash nor whitespace.
fn is_id_part(part: &str) -> bool {
    !part.is_empty() && !part.contains(|c: char| c == '/' || c.is_whitespace())
}

/// A repository of the model catalogue, as a search lists it.
///
/// The fields are public because it is plain data: the repository id
/// checks its own form, and no rule links the fields.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteModel {
    /// Which repository this is.
    pub repository: RepositoryId,
    /// The licence the publisher declared, as the catalogue names it
    /// ("apache-2.0", "llama3.1", "other"...), or `None` when there is
    /// none. Not always an SPDX identifier.
    pub licence: Option<String>,
    /// How many times its files were downloaded, as the catalogue counts.
    pub downloads: u64,
    /// The formats its files are in, as the catalogue tags it, each once:
    /// those a search can look for.
    pub formats: Vec<ModelFormat>,
    /// The names of its files, folders included. A search gives no size nor
    /// checksum: listing the repository's files does.
    pub file_names: Vec<String>,
    /// What the catalogue says of its models.
    pub facts: RepositoryFacts,
}

/// What the catalogue says of a repository's models, besides its files.
///
/// The fields are public because it is plain data: no rule links them.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct RepositoryFacts {
    /// Whether the publisher asks users to accept terms, or to be
    /// approved, before they may download its files.
    pub gated: bool,
    /// The model its publisher says it holds a compressed version of, if it
    /// is one's.
    pub quantized_from: Option<RepositoryId>,
    /// What its GGUF models share.
    pub gguf: FormatFacts,
    /// What it says of its safetensors model.
    pub safetensors: FormatFacts,
}

impl RepositoryFacts {
    /// What the catalogue says of its models in `format`.
    pub fn of(&self, format: ModelFormat) -> &FormatFacts {
        match format {
            ModelFormat::Gguf => &self.gguf,
            ModelFormat::Safetensors => &self.safetensors,
        }
    }
}

/// What the catalogue says of a repository's models in one format. A fact
/// set to `None`, or [`CatalogTemplate::Unknown`], is not known.
///
/// The fields are public because it is plain data: no rule links them.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct FormatFacts {
    /// Their architecture, the family of networks they belong to, which
    /// decides whether an engine runs them: the one its GGUF files name
    /// (`general.architecture`, such as "gemma3"), or its `config.json` for
    /// its safetensors model (`model_type`). Not always the same name for
    /// the same family.
    pub architecture: Option<String>,
    /// The class of network its `config.json` names for its safetensors
    /// model (`architectures`, such as "Qwen2ForCausalLM"): models of one
    /// architecture may be made for other uses than chatting.
    pub network_class: Option<String>,
    /// What it says of their chat template.
    pub chat_template: CatalogTemplate,
    /// The types of numbers their weights hold.
    pub tensor_types: Option<Vec<String>>,
    /// The method their safetensors weights are compressed by, if any: its
    /// name, or what the catalogue tells of it when it has none.
    pub quantization_method: Option<String>,
    /// How many numbers their safetensors weights hold.
    pub weight_count: Option<u64>,
    /// The size of the one file, or of the one split model, the catalogue
    /// read all this in, when it reads one of the repository's GGUF files
    /// for all of them. It may be a companion, whose own facts say nothing
    /// of the models: see [`Self::of_models_among`].
    pub described_bytes: Option<u64>,
}

impl FormatFacts {
    /// What these facts say of the models among `candidates`, the
    /// repository's: all of it, unless they were read in a file that goes
    /// with a model (a LoRA adapter, a prediction head, a projector); then
    /// nothing. Its size tells which file that was. When no candidate has
    /// it, as in a search, whose results give no size, facts that look like
    /// a companion's are doubted if the repository holds one: those without
    /// a chat template, which models have and most companions do not, and
    /// those naming an architecture `engine` knows as no chat model's, such
    /// as a draft's, which may carry its model's template.
    pub fn of_models_among(&self, candidates: &[Candidate], engine: &EngineAbilities) -> Self {
        let Some(described_bytes) = self.described_bytes else {
            return self.clone();
        };
        let is_companion = |candidate: &Candidate| candidate.form() == CandidateForm::Companion;
        let described = candidates
            .iter()
            .find(|candidate| candidate.weights_bytes() == described_bytes);
        let of_a_companion = match described {
            Some(candidate) => is_companion(candidate),
            None => {
                let architecture = self.architecture.as_deref();
                let never_chats = architecture.is_some_and(|name| {
                    matches!(engine.refusal_of(name), Some(Reason::NotChatModel(_)))
                });
                let without_template = !matches!(self.chat_template, CatalogTemplate::Present(_));
                (without_template || never_chats) && candidates.iter().any(is_companion)
            }
        };
        if of_a_companion {
            Self::default()
        } else {
            self.clone()
        }
    }
}

/// What the catalogue says of a chat template.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum CatalogTemplate {
    /// It says nothing of it.
    #[default]
    Unknown,
    /// It says there is none.
    Absent,
    /// It gives this one.
    Present(ChatTemplate),
}

impl RemoteModel {
    /// Who publishes the model, taken from its repository id.
    pub fn author(&self) -> &str {
        self.repository.owner()
    }

    /// Whether it has files in `format`.
    pub fn offers(&self, format: ModelFormat) -> bool {
        self.formats.contains(&format)
    }

    /// The architecture of its model in `format`, when it offers that
    /// format and the catalogue names the architecture.
    pub fn architecture(&self, format: ModelFormat) -> Option<&str> {
        if !self.offers(format) {
            return None;
        }
        self.facts.of(format).architecture.as_deref()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ModelFormat;

    #[test]
    fn a_repository_id_keeps_its_text_and_gives_its_owner_and_name() {
        let id = RepositoryId::new("Qwen/Qwen2.5-7B-Instruct-GGUF").unwrap();

        assert_eq!(id.as_str(), "Qwen/Qwen2.5-7B-Instruct-GGUF");
        assert_eq!(id.owner(), "Qwen");
        assert_eq!(id.name(), "Qwen2.5-7B-Instruct-GGUF");
    }

    #[test]
    fn a_repository_id_not_made_of_an_owner_and_a_name_is_rejected() {
        let wrong = [
            "",
            "gpt2",
            "/name",
            "owner/",
            "owner/name/extra",
            "owner /name",
            "owner/my model",
        ];

        for id in wrong {
            assert_eq!(
                RepositoryId::new(id),
                Err(DomainError::InvalidRepositoryId),
                "{id:?}"
            );
        }
    }

    fn llama() -> RemoteModel {
        RemoteModel {
            repository: RepositoryId::new("bartowski/Llama-3.2-3B-Instruct-GGUF").unwrap(),
            licence: Some("llama3.2".to_owned()),
            downloads: 120_000,
            formats: vec![ModelFormat::Gguf],
            file_names: vec!["Llama-3.2-3B-Instruct-Q4_K_M.gguf".to_owned()],
            facts: RepositoryFacts::default(),
        }
    }

    /// Facts naming these architectures, and no more.
    fn architectures(gguf: Option<&str>, safetensors: Option<&str>) -> RepositoryFacts {
        let of = |name: Option<&str>| FormatFacts {
            architecture: name.map(str::to_owned),
            ..FormatFacts::default()
        };
        RepositoryFacts {
            gguf: of(gguf),
            safetensors: of(safetensors),
            ..RepositoryFacts::default()
        }
    }

    #[test]
    fn a_remote_model_s_author_is_the_owner_of_its_repository() {
        assert_eq!(llama().author(), "bartowski");
    }

    #[test]
    fn a_remote_model_offers_the_formats_it_lists() {
        let both = RemoteModel {
            formats: vec![ModelFormat::Gguf, ModelFormat::Safetensors],
            ..llama()
        };

        assert!(llama().offers(ModelFormat::Gguf));
        assert!(!llama().offers(ModelFormat::Safetensors));
        assert!(both.offers(ModelFormat::Safetensors));
    }

    #[test]
    fn a_remote_model_names_the_architecture_of_each_format_it_offers() {
        let both = RemoteModel {
            formats: vec![ModelFormat::Gguf, ModelFormat::Safetensors],
            facts: architectures(Some("qwen35"), Some("qwen3_5")),
            ..llama()
        };

        assert_eq!(both.architecture(ModelFormat::Gguf), Some("qwen35"));
        assert_eq!(both.architecture(ModelFormat::Safetensors), Some("qwen3_5"));
        assert_eq!(llama().architecture(ModelFormat::Gguf), None);
    }

    #[test]
    fn a_remote_model_has_no_architecture_in_a_format_it_does_not_offer() {
        // The hub gives the configuration of a repository holding only
        // GGUF files: the original model's.
        let gguf_only = RemoteModel {
            facts: architectures(None, Some("qwen3_5")),
            ..llama()
        };

        assert_eq!(gguf_only.architecture(ModelFormat::Safetensors), None);
    }

    /// What a catalogue read in one GGUF file of `described_bytes` bytes.
    fn summary(
        architecture: &str,
        chat_template: CatalogTemplate,
        described_bytes: u64,
    ) -> FormatFacts {
        FormatFacts {
            architecture: Some(architecture.to_owned()),
            chat_template,
            described_bytes: Some(described_bytes),
            ..FormatFacts::default()
        }
    }

    /// An engine that knows "dflash" as no chat model's architecture.
    fn engine() -> EngineAbilities {
        let strings = |items: &[&str]| items.iter().map(|item| (*item).to_owned()).collect();
        EngineAbilities {
            format: ModelFormat::Gguf,
            engine: "llama.cpp".to_owned(),
            chat_architectures: strings(&["qwen4exp"]),
            not_chat_architectures: strings(&["dflash"]),
            network_classes: Vec::new(),
            tensor_types: Vec::new(),
            tensor_type_numbers: Vec::new(),
            quantization_methods: Vec::new(),
            loaded_number_bytes: None,
            loaded_number_bytes_of: Vec::new(),
        }
    }

    fn template() -> CatalogTemplate {
        CatalogTemplate::Present(ChatTemplate::new("{{ messages }}"))
    }

    /// The candidates of a repository of two quantizations and a LoRA
    /// adapter, of 16,000, 29,000 and 700 bytes.
    fn with_adapter() -> Vec<Candidate> {
        let file = |name: &str, size_bytes: u64| {
            let sha256 = crate::Sha256::from_hex(&"ab".repeat(32)).unwrap();
            crate::ModelFile::new(name, size_bytes, sha256).unwrap()
        };
        Candidate::in_repository(&[
            file("Qwen4-35B-Q4_K_M.gguf", 16_000),
            file("Qwen4-35B-Q8_0.gguf", 29_000),
            file("Qwen4-35B-LoRA.gguf", 700),
        ])
    }

    #[test]
    fn what_is_read_in_one_model_file_stands_for_every_model() {
        let facts = summary("qwen4exp", template(), 16_000);
        let no_template = summary("qwen4exp", CatalogTemplate::Absent, 29_000);

        assert_eq!(facts.of_models_among(&with_adapter(), &engine()), facts);
        assert_eq!(
            no_template.of_models_among(&with_adapter(), &engine()),
            no_template
        );
    }

    #[test]
    fn what_is_read_in_a_companion_file_says_nothing_of_the_models() {
        let adapter = summary("qwen4exp", CatalogTemplate::Absent, 700);

        assert_eq!(
            adapter.of_models_among(&with_adapter(), &engine()),
            FormatFacts::default()
        );
    }

    #[test]
    fn a_file_not_found_that_looks_like_a_companion_may_be_one() {
        // As in a search, which gives no size.
        let names = ["Qwen4-35B-Q4_K_M.gguf", "Qwen4-35B-LoRA.gguf"].map(str::to_owned);
        let candidates = Candidate::named(&names);
        let alone = Candidate::named(&names[..1]);
        let no_template = summary("qwen4exp", CatalogTemplate::Absent, 700);
        let draft = summary("dflash", template(), 700);
        let with_template = summary("qwen4exp", template(), 16_000);

        assert_eq!(
            no_template.of_models_among(&candidates, &engine()),
            FormatFacts::default()
        );
        assert_eq!(no_template.of_models_among(&alone, &engine()), no_template);
        assert_eq!(
            draft.of_models_among(&candidates, &engine()),
            FormatFacts::default()
        );
        assert_eq!(draft.of_models_among(&alone, &engine()), draft);
        assert_eq!(
            with_template.of_models_among(&candidates, &engine()),
            with_template
        );
    }

    #[test]
    fn a_configuration_describes_its_repository_s_model_whatever_the_files() {
        let configuration = FormatFacts {
            described_bytes: None,
            ..summary("qwen2", CatalogTemplate::Absent, 0)
        };

        assert_eq!(
            configuration.of_models_among(&with_adapter(), &engine()),
            configuration
        );
    }
}
