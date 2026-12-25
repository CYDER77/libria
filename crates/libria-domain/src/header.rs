use crate::{
    CandidateForm, ChatTemplate, ConversationMemory, EngineAbilities, MemoryShortage, Reason,
    SamplingSetting, WeightsSize,
};

/// What a model's file says of itself in its header, before its weights:
/// known without loading the model, nor even having all of the file.
///
/// The fields are public because it is plain data: no rule links them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HeaderFacts {
    /// What the file is: a whole model, or the first part of a split one
    /// ([`CandidateForm::Model`]), a file that goes with a model, or one
    /// that holds only some of a model's layers.
    pub form: CandidateForm,
    /// The architecture the file names, or `None` when it names none, as
    /// the files of image and video generators do.
    pub architecture: Option<String>,
    /// Whether the file holds some layer of a model: a chat model is made
    /// of layers. The first part of a split model stands for the others,
    /// which may hold them all.
    pub holds_layers: bool,
    /// The types of the numbers its weights hold, by the numbers GGUF gives
    /// them, each once.
    pub tensor_types: Vec<u32>,
    /// How many weights its layers hold, and their bytes: what the model's
    /// quality depends on. Its other tensors, such as the table of
    /// embeddings, are often kept finer and would hide how coarse the rest
    /// is. The last tensor of a file does not count: its size is not in the
    /// header. Zero when the file says nothing of it, as the first part of a
    /// split model that leaves its layers to the others.
    pub layer_weights: WeightsSize,
    /// The fewest bytes the whole file takes, which its header tells: a
    /// shorter file was cut.
    pub least_file_bytes: u64,
    /// What a conversation takes in memory, and how long it may be.
    pub conversation: ConversationMemory,
    /// The sampling settings its publisher recommends a value for, which
    /// the engine applies by itself.
    pub recommended_sampling: Vec<SamplingSetting>,
    /// The chat template in the file, if there is one.
    pub chat_template: Option<ChatTemplate>,
}

/// What the first bytes of a GGUF file turned out to be, for a file of the
/// catalogue: one that is no GGUF file, whatever its name, makes no more
/// sense than a damaged one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FileHeader {
    /// A whole header, which says this.
    Read(HeaderFacts),
    /// No header that makes sense.
    Damaged,
}

/// What stands for the architecture of a file that names none.
const UNNAMED: &str = "(none named)";

impl HeaderFacts {
    /// Why `engine` cannot chat with the model of this file of `file_bytes`
    /// bytes, or `None` when its header proves nothing against it: the
    /// engine may still refuse it, for its chat template or its weights,
    /// which a header does not judge.
    ///
    /// The checks run in the order of [`Reason`]'s variants, as
    /// [`judge`](crate::judge)'s do.
    pub fn refusal(&self, engine: &EngineAbilities, file_bytes: u64) -> Option<Reason> {
        match self.form {
            CandidateForm::Companion => return Some(Reason::CompanionFile),
            CandidateForm::Incomplete => return Some(Reason::MissingFiles(None)),
            CandidateForm::Model => {}
        }
        if file_bytes < self.least_file_bytes {
            return Some(Reason::DamagedFile);
        }
        let Some(architecture) = &self.architecture else {
            return Some(Reason::NotChatModel(UNNAMED.to_owned()));
        };
        let refusal = engine.refusal_of(architecture);
        // A file without layers may be a voice, whose parts have other
        // names: only then is it no companion.
        if !self.holds_layers && !matches!(refusal, Some(Reason::NotChatModel(_))) {
            return Some(Reason::CompanionFile);
        }
        refusal
            .or_else(|| self.unknown_tensor_type(engine))
            .or_else(|| {
                let no_template = self.chat_template.is_none();
                no_template.then_some(Reason::NoChatTemplate)
            })
    }

    /// Why `engine` cannot read this file of `file_bytes` bytes, a later part
    /// of a split model, or `None` when its header proves nothing against it.
    /// Its header describes only the weights it holds: the first part's
    /// speaks for the model ([`Self::refusal`]).
    pub fn part_refusal(&self, engine: &EngineAbilities, file_bytes: u64) -> Option<Reason> {
        if file_bytes < self.least_file_bytes {
            return Some(Reason::DamagedFile);
        }
        self.unknown_tensor_type(engine)
    }

    /// The first type of numbers in the weights that `engine` does not know.
    fn unknown_tensor_type(&self, engine: &EngineAbilities) -> Option<Reason> {
        self.tensor_types
            .iter()
            .find(|number| !engine.tensor_type_numbers.contains(number))
            .map(|number| Reason::UnknownTensorType(number.to_string()))
    }

    /// By how much the model, whose file takes `file_bytes`, clearly cannot
    /// fit in `available_bytes` of memory; `None` when it may fit.
    ///
    /// Counts the least a model needs, so as never to refuse one that would
    /// run: its weights, as large as its file, and the shortest conversation
    /// worth loading it for ([`ConversationMemory::shortest_context`]).
    pub fn memory_shortage(&self, file_bytes: u64, available_bytes: u64) -> Option<MemoryShortage> {
        self.conversation.shortage(file_bytes, available_bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ModelFormat;

    fn llama() -> EngineAbilities {
        let strings = |items: &[&str]| items.iter().map(|item| (*item).to_owned()).collect();
        EngineAbilities {
            format: ModelFormat::Gguf,
            engine: "llama.cpp".to_owned(),
            chat_architectures: strings(&["qwen2", "llama"]),
            not_chat_architectures: strings(&["bert", "clip"]),
            network_classes: Vec::new(),
            tensor_types: strings(&["F16", "Q4_K"]),
            tensor_type_numbers: vec![1, 12],
            quantization_methods: Vec::new(),
            loaded_number_bytes: None,
            loaded_number_bytes_of: Vec::new(),
        }
    }

    /// The header of a chat model the engine runs.
    fn qwen() -> HeaderFacts {
        HeaderFacts {
            form: CandidateForm::Model,
            architecture: Some("qwen2".to_owned()),
            holds_layers: true,
            tensor_types: vec![1, 12],
            layer_weights: WeightsSize::default(),
            least_file_bytes: 1_000,
            conversation: ConversationMemory::default(),
            recommended_sampling: Vec::new(),
            chat_template: Some(ChatTemplate::new("{{ messages }}")),
        }
    }

    #[test]
    fn a_chat_model_the_engine_knows_is_not_refused() {
        assert_eq!(qwen().refusal(&llama(), 1_000), None);
    }

    #[test]
    fn a_file_that_goes_with_a_model_is_refused_as_such() {
        let projector = HeaderFacts {
            form: CandidateForm::Companion,
            architecture: Some("clip".to_owned()),
            chat_template: None,
            ..qwen()
        };

        assert_eq!(
            projector.refusal(&llama(), 1_000),
            Some(Reason::CompanionFile)
        );
    }

    #[test]
    fn a_file_with_only_part_of_a_model_is_refused_as_such() {
        let head = HeaderFacts {
            form: CandidateForm::Incomplete,
            ..qwen()
        };

        assert_eq!(
            head.refusal(&llama(), 1_000),
            Some(Reason::MissingFiles(None))
        );
    }

    #[test]
    fn a_model_that_does_not_chat_is_told_from_one_the_engine_does_not_know() {
        let of = |architecture: &str| HeaderFacts {
            architecture: Some(architecture.to_owned()),
            chat_template: None,
            ..qwen()
        };

        assert_eq!(
            of("bert").refusal(&llama(), 1_000),
            Some(Reason::NotChatModel("bert".to_owned()))
        );
        assert_eq!(
            of("strata-ple").refusal(&llama(), 1_000),
            Some(Reason::UnknownArchitecture("strata-ple".to_owned()))
        );
    }

    #[test]
    fn a_file_without_the_layers_of_the_model_it_names_goes_with_that_model() {
        // The per-layer embeddings of a model, published apart, whether the
        // engine knows the architecture named or not.
        for architecture in ["qwen2", "strata-ple"] {
            let embeddings = HeaderFacts {
                architecture: Some(architecture.to_owned()),
                holds_layers: false,
                ..qwen()
            };

            assert_eq!(
                embeddings.refusal(&llama(), 1_000),
                Some(Reason::CompanionFile),
                "{architecture}"
            );
        }
    }

    #[test]
    fn a_model_of_another_kind_without_layers_does_not_chat_rather_than_go_with_one() {
        // A voice, or an image generator whose file says nothing of it.
        let voice = HeaderFacts {
            architecture: Some("bert".to_owned()),
            holds_layers: false,
            ..qwen()
        };
        let generator = HeaderFacts {
            architecture: None,
            ..voice.clone()
        };

        assert_eq!(
            voice.refusal(&llama(), 1_000),
            Some(Reason::NotChatModel("bert".to_owned()))
        );
        assert_eq!(
            generator.refusal(&llama(), 1_000),
            Some(Reason::NotChatModel("(none named)".to_owned()))
        );
    }

    #[test]
    fn a_file_that_names_no_architecture_is_no_chat_model() {
        // MiniMax-H3's video generator: tensors, and nothing about them.
        let generator = HeaderFacts {
            architecture: None,
            chat_template: None,
            ..qwen()
        };

        assert_eq!(
            generator.refusal(&llama(), 1_000),
            Some(Reason::NotChatModel("(none named)".to_owned()))
        );
    }

    #[test]
    fn a_model_without_a_chat_template_is_refused() {
        let base = HeaderFacts {
            chat_template: None,
            ..qwen()
        };

        assert_eq!(base.refusal(&llama(), 1_000), Some(Reason::NoChatTemplate));
    }

    #[test]
    fn a_file_shorter_than_its_header_says_is_damaged() {
        assert_eq!(
            qwen().refusal(&llama(), 999),
            Some(Reason::DamagedFile),
            "cut"
        );
        assert_eq!(qwen().refusal(&llama(), 5_000), None);
    }

    #[test]
    fn a_file_cut_short_is_damaged_whatever_its_architecture() {
        let unknown = HeaderFacts {
            architecture: Some("lfm9".to_owned()),
            ..qwen()
        };

        assert_eq!(unknown.refusal(&llama(), 10), Some(Reason::DamagedFile));
    }

    #[test]
    fn numbers_of_a_type_the_engine_does_not_know_are_refused_with_its_number() {
        // llama.cpp's numbers have holes: 100 is below the largest it knows.
        let exotic = HeaderFacts {
            tensor_types: vec![1, 145, 100],
            chat_template: None,
            ..qwen()
        };

        assert_eq!(
            exotic.refusal(&llama(), 1_000),
            Some(Reason::UnknownTensorType("145".to_owned()))
        );
    }

    #[test]
    fn a_model_larger_than_the_memory_is_short_of_it() {
        let shortage = qwen().memory_shortage(8_000, 5_000);

        assert_eq!(
            shortage,
            Some(MemoryShortage {
                needed_bytes: 8_000,
                available_bytes: 5_000
            })
        );
        assert_eq!(qwen().memory_shortage(5_000, 5_000), None);
    }

    #[test]
    fn the_shortest_conversation_must_fit_in_memory_beside_the_weights() {
        let taking = |bytes_per_token: u64| HeaderFacts {
            conversation: ConversationMemory {
                bytes_per_token: Some(bytes_per_token),
                trained_context: Some(32_768),
            },
            ..qwen()
        };
        let model = taking(10);

        // 16,384 tokens of 10 bytes.
        assert_eq!(model.memory_shortage(5_000, 168_840), None);
        assert_eq!(
            model.memory_shortage(5_000, 168_839),
            Some(MemoryShortage {
                needed_bytes: 168_840,
                available_bytes: 168_839
            })
        );
        // A header may claim anything.
        let absurd = taking(u64::MAX);
        assert!(absurd.memory_shortage(5_000, 10_000).is_some());
    }

    #[test]
    fn a_later_part_of_a_split_model_answers_for_its_weights_only() {
        // It names no architecture and holds no template: the first does.
        let part = HeaderFacts {
            form: CandidateForm::Incomplete,
            architecture: None,
            chat_template: None,
            ..qwen()
        };
        let exotic = HeaderFacts {
            tensor_types: vec![1, 145],
            ..part.clone()
        };

        assert_eq!(part.part_refusal(&llama(), 1_000), None);
        assert_eq!(part.part_refusal(&llama(), 999), Some(Reason::DamagedFile));
        assert_eq!(
            exotic.part_refusal(&llama(), 1_000),
            Some(Reason::UnknownTensorType("145".to_owned()))
        );
    }
}
