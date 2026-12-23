use std::collections::BTreeMap;
use std::sync::LazyLock;

use serde::Deserialize;

/// What the pinned build of llama.cpp can run, as `just engine-capabilities`
/// read it in its sources.
#[derive(Debug, Default, Deserialize)]
pub(crate) struct Capabilities {
    /// The build's number, such as `b13368`.
    pub(crate) build: String,
    /// The architectures of the chat models it runs.
    pub(crate) chat_architectures: Vec<String>,
    /// Those it knows, of models that do not chat.
    pub(crate) not_chat_architectures: Vec<String>,
    /// The types of numbers it reads in weights, with their number in GGUF
    /// files.
    pub(crate) tensor_types: BTreeMap<String, u32>,
}

/// The capabilities of the pinned build, built into the crate: they change
/// with the pin, never at run time.
pub(crate) fn capabilities() -> &'static Capabilities {
    static CAPABILITIES: LazyLock<Capabilities> = LazyLock::new(|| {
        let text = include_str!("../../../engines/llama-server-capabilities.toml");
        // It always parses: the text is part of the program, and a test
        // reads it. Without it, no architecture would be known.
        toml::from_str(text).unwrap_or_default()
    });
    &CAPABILITIES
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
