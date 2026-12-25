//! The `InferenceEngine` and `EngineDescription` contracts, run against the
//! adapter with a fake server that needs no model: every rule runs with
//! `just test`. tests/real_server.rs runs the same rules with the real one.

#![cfg(any(target_os = "linux", windows))]
// Clippy treats only `#[test]` functions as test code, not the helpers
// below; but this whole file is tests, where failing loudly is the point.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::fs;
use std::num::NonZeroU32;

use common::FakeInstall;
use libria_application::contract::inference_engine::{CONTEXT_WINDOW_TOKENS, EngineBench};
use libria_domain::{ModelDescriptor, ModelFormat};
use libria_llama_server::{LlamaServerDescription, LlamaServerEngine, LlamaServerSettings};

impl EngineBench for FakeInstall {
    type Engine = LlamaServerEngine;

    fn engine(&mut self) -> LlamaServerEngine {
        FakeInstall::engine(
            self,
            LlamaServerSettings {
                context_size: NonZeroU32::new(CONTEXT_WINDOW_TOKENS),
                ..LlamaServerSettings::default()
            },
        )
    }

    fn chat_model(&mut self) -> ModelDescriptor {
        self.model().descriptor()
    }

    fn missing_model(&mut self) -> ModelDescriptor {
        let path = self.model_path("missing.gguf");
        ModelDescriptor::new("Missing", path, ModelFormat::Gguf).unwrap()
    }

    fn damaged_model(&mut self) -> ModelDescriptor {
        // A GGUF signature followed by a version that does not exist.
        let path = self.model_path("damaged.gguf");
        fs::write(&path, b"GGUF\0\0\0\0").unwrap();
        ModelDescriptor::new("Damaged", path, ModelFormat::Gguf).unwrap()
    }

    fn foreign_model(&mut self) -> ModelDescriptor {
        let folder = self.model_path("");
        ModelDescriptor::new("Folder", folder, ModelFormat::Safetensors).unwrap()
    }
}

mod engine {
    use super::*;

    libria_application::inference_engine_contract!(FakeInstall::new);
}

mod description {
    use std::ops::Deref;

    use libria_application::ports::EngineDescription;
    use libria_domain::{
        Access, Candidate, ChatTemplate, ConversationMemory, EngineAbilities, ModelFacts,
        ModelFile, Reason, Sha256, TemplateFact, Verdict, judge,
    };

    use super::*;

    /// A description with the engine it describes, whose folder goes when
    /// the test ends.
    struct Described(LlamaServerDescription, #[allow(dead_code)] FakeInstall);

    impl Described {
        fn new() -> Self {
            let install = FakeInstall::new();
            Self(LlamaServerDescription::new(install.program()), install)
        }
    }

    impl Deref for Described {
        type Target = LlamaServerDescription;

        fn deref(&self) -> &LlamaServerDescription {
            &self.0
        }
    }

    impl EngineDescription for Described {
        fn abilities(&self) -> EngineAbilities {
            self.0.abilities()
        }

        fn accepts_chat_template(&self, template: &ChatTemplate) -> Option<bool> {
            self.0.accepts_chat_template(template)
        }
    }

    libria_application::engine_description_contract!(Described::new, ModelFormat::Gguf);

    #[test]
    fn the_abilities_are_those_of_the_pinned_build() {
        let abilities = Described::new().abilities();

        let pin = include_str!("../../../engines/llama-server.toml");
        let build = abilities.engine.split(' ').nth(1).unwrap().to_owned();
        assert!(pin.contains(&format!("build = \"{build}\"")), "{build}");
        // Known to this build, not to older ones.
        assert!(abilities.chat_architectures.contains(&"lfm3".to_owned()));
        assert_eq!(abilities.tensor_types.first(), Some(&"F32".to_owned()));
        assert!(abilities.tensor_types.contains(&"PTQ1_0".to_owned()));
    }

    #[test]
    fn the_compatibility_verdict_follows_these_abilities() {
        let abilities = Described::new().abilities();
        let verdict = |architecture: &str| {
            let checksum = Sha256::from_hex(&"ab".repeat(32)).unwrap();
            let file = ModelFile::new("model-Q4_K_M.gguf", 1 << 30, checksum).unwrap();
            let facts = ModelFacts {
                candidate: Candidate::in_repository(&[file]).remove(0),
                architecture: Some(architecture.to_owned()),
                network_class: None,
                chat_template: TemplateFact::Accepted { reasoning: false },
                tensor_types: None,
                quality: None,
                quantization_method: None,
                weight_count: None,
                access: Access::Granted,
                conversation: ConversationMemory::default(),
                total_memory: None,
                available_memory: None,
            };
            judge(&facts, &abilities)
        };

        assert_eq!(verdict("lfm3"), Verdict::Usable);
        assert_eq!(
            verdict("kokoro"),
            Verdict::Unusable(Reason::NotChatModel("kokoro".to_owned()))
        );
        assert!(matches!(
            verdict("strata-ple"),
            Verdict::Unusable(Reason::UnknownArchitecture(_))
        ));
    }

    #[test]
    fn a_template_the_server_never_judges_is_not_known() {
        let described = Described::new();
        let judged = std::time::Instant::now();

        assert_eq!(
            described.accepts_chat_template(&ChatTemplate::new("{# hang #}")),
            None
        );

        assert!(judged.elapsed() < std::time::Duration::from_secs(20));
    }

    #[test]
    fn an_engine_not_installed_knows_nothing_of_a_template() {
        let described = Described::new();
        fs::remove_dir_all(described.1.engine_folder()).unwrap();

        assert_eq!(
            described.accepts_chat_template(&ChatTemplate::new("{{ messages }}")),
            None
        );
    }

    #[test]
    fn a_template_is_judged_once_whichever_clone_is_asked() {
        // A page of Discover has the same few templates again and again.
        let described = Described::new();
        let clone = described.0.clone();
        let accepted = ChatTemplate::new("{{ messages }}");
        let refused = ChatTemplate::new("{{ raise_exception('no') }}");
        assert_eq!(described.accepts_chat_template(&accepted), Some(true));
        assert_eq!(described.accepts_chat_template(&refused), Some(false));

        // Judging again would need the engine.
        fs::remove_dir_all(described.1.engine_folder()).unwrap();

        assert_eq!(clone.accepts_chat_template(&accepted), Some(true));
        assert_eq!(clone.accepts_chat_template(&refused), Some(false));
    }
}
