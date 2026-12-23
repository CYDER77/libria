use crate::{CandidateForm, ChatTemplate, EngineAbilities, Reason};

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
    /// The chat template in the file, if there is one.
    pub chat_template: Option<ChatTemplate>,
}

/// What stands for the architecture of a file that names none.
const UNNAMED: &str = "(none named)";

impl HeaderFacts {
    /// Why `engine` cannot chat with the model, or `None` when its header
    /// proves nothing against it: the engine may still refuse it, for its
    /// chat template or its weights, which a header does not judge.
    ///
    /// The checks run in the order of [`Reason`]'s variants, as
    /// [`judge`](crate::judge)'s do.
    pub fn refusal(&self, engine: &EngineAbilities) -> Option<Reason> {
        match self.form {
            CandidateForm::Companion => return Some(Reason::CompanionFile),
            CandidateForm::Incomplete => return Some(Reason::MissingFiles),
            CandidateForm::Model | CandidateForm::Split => {}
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
        refusal.or_else(|| {
            let no_template = self.chat_template.is_none();
            no_template.then_some(Reason::NoChatTemplate)
        })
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
            tensor_types: strings(&["F16", "Q4_K"]),
            quantization_methods: Vec::new(),
        }
    }

    /// The header of a chat model the engine runs.
    fn qwen() -> HeaderFacts {
        HeaderFacts {
            form: CandidateForm::Model,
            architecture: Some("qwen2".to_owned()),
            holds_layers: true,
            chat_template: Some(ChatTemplate::new("{{ messages }}")),
        }
    }

    #[test]
    fn a_chat_model_the_engine_knows_is_not_refused() {
        assert_eq!(qwen().refusal(&llama()), None);
    }

    #[test]
    fn a_file_that_goes_with_a_model_is_refused_as_such() {
        let projector = HeaderFacts {
            form: CandidateForm::Companion,
            architecture: Some("clip".to_owned()),
            chat_template: None,
            ..qwen()
        };

        assert_eq!(projector.refusal(&llama()), Some(Reason::CompanionFile));
    }

    #[test]
    fn a_file_with_only_part_of_a_model_is_refused_as_such() {
        let head = HeaderFacts {
            form: CandidateForm::Incomplete,
            ..qwen()
        };

        assert_eq!(head.refusal(&llama()), Some(Reason::MissingFiles));
    }

    #[test]
    fn a_model_that_does_not_chat_is_told_from_one_the_engine_does_not_know() {
        let of = |architecture: &str| HeaderFacts {
            architecture: Some(architecture.to_owned()),
            chat_template: None,
            ..qwen()
        };

        assert_eq!(
            of("bert").refusal(&llama()),
            Some(Reason::NotChatModel("bert".to_owned()))
        );
        assert_eq!(
            of("strata-ple").refusal(&llama()),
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
                embeddings.refusal(&llama()),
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
            voice.refusal(&llama()),
            Some(Reason::NotChatModel("bert".to_owned()))
        );
        assert_eq!(
            generator.refusal(&llama()),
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
            generator.refusal(&llama()),
            Some(Reason::NotChatModel("(none named)".to_owned()))
        );
    }

    #[test]
    fn a_model_without_a_chat_template_is_refused() {
        let base = HeaderFacts {
            chat_template: None,
            ..qwen()
        };

        assert_eq!(base.refusal(&llama()), Some(Reason::NoChatTemplate));
    }
}
