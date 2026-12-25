use libria_domain::{
    CandidateForm, ChatTemplate, ConversationMemory, EngineAbilities, HeaderFacts, ModelFormat,
    WeightsSize,
};

use crate::ports::EngineDescription;

/// What a small engine of GGUF models can run: Qwen2 models, those of
/// [`gguf_chat_header`]. It knows "bert" and "clip" as no chat models.
pub fn gguf_abilities() -> EngineAbilities {
    let strings = |items: &[&str]| items.iter().map(|item| (*item).to_owned()).collect();
    EngineAbilities {
        format: ModelFormat::Gguf,
        engine: "fake engine".to_owned(),
        chat_architectures: strings(&["qwen2"]),
        not_chat_architectures: strings(&["bert", "clip"]),
        network_classes: Vec::new(),
        tensor_types: strings(&["F32", "Q4_K"]),
        tensor_type_numbers: vec![0, 12],
        quantization_methods: Vec::new(),
        loaded_number_bytes: None,
        loaded_number_bytes_of: Vec::new(),
    }
}

/// The header of a GGUF chat model that the engine of [`gguf_abilities`]
/// runs.
pub fn gguf_chat_header() -> HeaderFacts {
    HeaderFacts {
        form: CandidateForm::Model,
        architecture: Some("qwen2".to_owned()),
        holds_layers: true,
        tensor_types: Vec::new(),
        layer_weights: WeightsSize::default(),
        least_file_bytes: 0,
        conversation: ConversationMemory::default(),
        recommended_sampling: Vec::new(),
        chat_template: Some(ChatTemplate::new("{{ messages }}")),
    }
}

/// A description of an engine with the abilities a test gives it. It
/// accepts a chat template that lays out the conversation, one that reads
/// `messages`, unless the test told it to refuse that template; it cannot
/// try one that says "slowly", nor any once told so.
#[derive(Debug, Clone)]
pub struct FakeEngineDescription {
    abilities: EngineAbilities,
    refused: Vec<String>,
    tries_templates: bool,
}

impl FakeEngineDescription {
    /// An engine with `abilities`.
    pub fn new(abilities: EngineAbilities) -> Self {
        Self {
            abilities,
            refused: Vec::new(),
            tries_templates: true,
        }
    }

    /// The same engine, refusing the template whose source is `source`.
    pub fn refusing(mut self, source: &str) -> Self {
        self.refused.push(source.to_owned());
        self
    }

    /// The same engine, not installed: it cannot try any template.
    pub fn unable_to_try_templates(mut self) -> Self {
        self.tries_templates = false;
        self
    }
}

impl EngineDescription for FakeEngineDescription {
    fn abilities(&self) -> EngineAbilities {
        self.abilities.clone()
    }

    fn accepts_chat_template(&self, template: &ChatTemplate) -> Option<bool> {
        let source = template.source();
        let tried = self.tries_templates && !source.contains("slowly");
        tried.then(|| {
            source.contains("messages") && !self.refused.iter().any(|refused| refused == source)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    mod contract {
        use super::*;

        crate::engine_description_contract!(
            || FakeEngineDescription::new(gguf_abilities()),
            ModelFormat::Gguf
        );
    }

    #[test]
    fn a_template_the_test_names_is_refused() {
        let source = "{% for message in messages %}{{ message.content }}{% endfor %}";
        let description = FakeEngineDescription::new(gguf_abilities()).refusing(source);

        assert_eq!(
            description.accepts_chat_template(&ChatTemplate::new(source)),
            Some(false)
        );
        assert_eq!(
            FakeEngineDescription::new(gguf_abilities())
                .accepts_chat_template(&ChatTemplate::new(source)),
            Some(true)
        );
    }
}
