use libria_domain::{ChatTemplate, EngineAbilities};

use crate::ports::EngineDescription;

/// A description of an engine with the abilities a test gives it. It
/// accepts a chat template that lays out the conversation, one that reads
/// `messages`, unless the test told it to refuse that template.
#[derive(Debug, Clone)]
pub struct FakeEngineDescription {
    abilities: EngineAbilities,
    refused: Vec<String>,
}

impl FakeEngineDescription {
    /// An engine with `abilities`.
    pub fn new(abilities: EngineAbilities) -> Self {
        Self {
            abilities,
            refused: Vec::new(),
        }
    }

    /// The same engine, refusing the template whose source is `source`.
    pub fn refusing(mut self, source: &str) -> Self {
        self.refused.push(source.to_owned());
        self
    }
}

impl EngineDescription for FakeEngineDescription {
    fn abilities(&self) -> EngineAbilities {
        self.abilities.clone()
    }

    fn accepts_chat_template(&self, template: &ChatTemplate) -> bool {
        let source = template.source();
        source.contains("messages") && !self.refused.iter().any(|refused| refused == source)
    }
}

#[cfg(test)]
mod tests {
    use libria_domain::ModelFormat;

    use super::*;

    fn abilities() -> EngineAbilities {
        EngineAbilities {
            format: ModelFormat::Gguf,
            engine: "fake engine".to_owned(),
            chat_architectures: vec!["qwen2".to_owned()],
            not_chat_architectures: vec!["bert".to_owned()],
            tensor_types: vec!["Q4_K".to_owned()],
            quantization_methods: Vec::new(),
        }
    }

    mod contract {
        use super::*;

        crate::engine_description_contract!(
            || FakeEngineDescription::new(abilities()),
            ModelFormat::Gguf
        );
    }

    #[test]
    fn a_template_the_test_names_is_refused() {
        let source = "{% for message in messages %}{{ message.content }}{% endfor %}";
        let description = FakeEngineDescription::new(abilities()).refusing(source);

        assert!(!description.accepts_chat_template(&ChatTemplate::new(source)));
        assert!(
            FakeEngineDescription::new(abilities())
                .accepts_chat_template(&ChatTemplate::new(source))
        );
    }
}
