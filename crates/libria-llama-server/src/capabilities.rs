use std::collections::BTreeMap;
use std::sync::LazyLock;

use libria_domain::{EngineAbilities, ModelFormat};
use serde::Deserialize;

/// What the pinned build of llama.cpp can run, as `just engine-capabilities`
/// read it in its sources.
#[derive(Debug, Default, Deserialize)]
struct Capabilities {
    /// The build's number, such as `b13368`.
    build: String,
    /// The architectures of the chat models it runs.
    chat_architectures: Vec<String>,
    /// Those it knows, of models that do not chat.
    not_chat_architectures: Vec<String>,
    /// The types of numbers it reads in weights, with their number in GGUF
    /// files.
    tensor_types: BTreeMap<String, u32>,
}

/// The capabilities of the pinned build, built into the crate: they change
/// with the pin, never at run time.
fn capabilities() -> &'static Capabilities {
    static CAPABILITIES: LazyLock<Capabilities> = LazyLock::new(|| {
        let text = include_str!("../../../engines/llama-server-capabilities.toml");
        // It always parses: the text is part of the program, and a test
        // reads it. Without it, no architecture would be known.
        toml::from_str(text).unwrap_or_default()
    });
    &CAPABILITIES
}

/// The name and version of the engine, for reports.
pub(crate) fn engine_name() -> String {
    format!("llama.cpp {} (llama-server)", capabilities().build)
}

/// The same, as the domain judges models with them.
pub(crate) fn abilities() -> EngineAbilities {
    let capabilities = capabilities();
    // In the order of their numbers, as llama.cpp lists them.
    let mut tensor_types: Vec<_> = capabilities.tensor_types.iter().collect();
    tensor_types.sort_by_key(|(_, number)| **number);
    EngineAbilities {
        format: ModelFormat::Gguf,
        engine: engine_name(),
        chat_architectures: capabilities.chat_architectures.clone(),
        not_chat_architectures: capabilities.not_chat_architectures.clone(),
        network_classes: Vec::new(),
        tensor_type_numbers: tensor_types.iter().map(|(_, number)| **number).collect(),
        tensor_types: tensor_types.into_iter().map(|(n, _)| n.clone()).collect(),
        // GGUF files hold their compressed types themselves.
        quantization_methods: Vec::new(),
        loaded_number_bytes: None,
        loaded_number_bytes_of: Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_committed_capabilities_are_read() {
        let capabilities = capabilities();

        assert!(capabilities.build.starts_with('b'), "{capabilities:?}");
        assert!(
            capabilities
                .chat_architectures
                .contains(&"qwen2".to_owned())
        );
        assert!(
            capabilities
                .not_chat_architectures
                .contains(&"clip".to_owned())
        );
        assert_eq!(capabilities.tensor_types.get("Q4_K"), Some(&12));
    }
}
