//! The facts of a repository, read from the hub's answers: its model's
//! details (`/api/models/<id>` with `expand` for `gguf`, `config`,
//! `safetensors` and `gated`), its files, and its `chat_template.jinja`.

use libria_application::use_cases::{CatalogTemplate, RepositoryFacts};
use libria_domain::{Candidate, CandidateForm, ChatTemplate, ModelFile, ModelFormat};
use serde_json::Value;

/// What became of a safetensors repository's own template file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum TemplateFile {
    /// The repository has no `chat_template.jinja` at its root.
    NotThere,
    /// The repository has one, which says this.
    Read(String),
    /// The repository has one, but the hub would not give it: a gated
    /// repository's files need an account.
    Unreadable,
}

/// The facts of a repository's GGUF models, from its `details` and its
/// `files`.
///
/// The hub sums up one GGUF file of the repository (`gguf`): the one, or
/// the parts of the split model, whose size is its `totalFileSize`. Its
/// architecture and chat template are taken as those of every model of
/// the repository, which share them, unless the file is a companion (a
/// vision projector, a prediction head, an adapter), whose own say nothing of the
/// model: then neither is known. A summary that names no architecture
/// says nothing known of the template either. The hub does not give a
/// GGUF file's tensor types.
pub(crate) fn gguf_facts(details: &Value, files: &[ModelFile]) -> RepositoryFacts {
    let summary = &details["gguf"];
    let architecture = summary["architecture"].as_str();
    let summed_up_a_model = architecture.is_some()
        && architecture != Some(PROJECTOR)
        && !summed_up(summary, files)
            .is_some_and(|candidate| candidate.form() == CandidateForm::Companion);
    let (architecture, chat_template) = if summed_up_a_model {
        (
            architecture.map(str::to_owned),
            template_of(
                summary["chat_template"].as_str(),
                &summary["bos_token"],
                &summary["eos_token"],
            ),
        )
    } else {
        (None, CatalogTemplate::Unknown)
    };
    RepositoryFacts {
        architecture,
        chat_template,
        tensor_types: None,
        quantization_method: None,
        gated: is_gated(details),
    }
}

/// The architecture of the vision projectors that go with the models that
/// see images.
const PROJECTOR: &str = "clip";

/// The GGUF candidate the hub's `summary` is of, among those of `files`:
/// the file, or the whole split model, of its `totalFileSize`.
fn summed_up(summary: &Value, files: &[ModelFile]) -> Option<Candidate> {
    let size = summary["totalFileSize"].as_u64()?;
    Candidate::in_repository(files)
        .into_iter()
        .find(|candidate| {
            candidate.format() == ModelFormat::Gguf && candidate.weights_bytes() == size
        })
}

/// The facts of a repository's safetensors model, from its `details` and
/// what became of its own template file, which takes precedence over the
/// template of `tokenizer_config.json` as it does in the engine.
pub(crate) fn safetensors_facts(details: &Value, template_file: TemplateFile) -> RepositoryFacts {
    let config = &details["config"];
    let tokenizer = &config["tokenizer_config"];
    let chat_template = if config.is_object() {
        match template_file {
            TemplateFile::Unreadable => CatalogTemplate::Unknown,
            TemplateFile::Read(source) => template_of(
                Some(&source),
                &tokenizer["bos_token"],
                &tokenizer["eos_token"],
            ),
            TemplateFile::NotThere => template_of(
                default_template(&tokenizer["chat_template"]),
                &tokenizer["bos_token"],
                &tokenizer["eos_token"],
            ),
        }
    } else {
        CatalogTemplate::Unknown
    };
    RepositoryFacts {
        architecture: config["model_type"].as_str().map(str::to_owned),
        chat_template,
        tensor_types: details["safetensors"]["parameters"]
            .as_object()
            .map(|types| types.keys().cloned().collect()),
        quantization_method: config["quantization_config"]["quant_method"]
            .as_str()
            .map(str::to_owned),
        gated: is_gated(details),
    }
}

/// The template of `source`, with the special tokens `bos` and `eos`, or
/// [`CatalogTemplate::Absent`] when there is no source.
fn template_of(source: Option<&str>, bos: &Value, eos: &Value) -> CatalogTemplate {
    match source {
        Some(source) => CatalogTemplate::Present(
            ChatTemplate::new(source).with_special_tokens(token_text(bos), token_text(eos)),
        ),
        None => CatalogTemplate::Absent,
    }
}

/// The text of a special token, written as its text or as the tokenizer's
/// description of it, which holds its text as `content`.
fn token_text(token: &Value) -> Option<&str> {
    token.as_str().or_else(|| token["content"].as_str())
}

/// The template a chat uses, of a `chat_template` field: the one, or the
/// one named "default" of several named ones.
fn default_template(field: &Value) -> Option<&str> {
    field.as_str().or_else(|| {
        field
            .as_array()?
            .iter()
            .find(|named| named["name"] == "default")?["template"]
            .as_str()
    })
}

/// Whether the hub says the repository is gated: `false`, or how access
/// is granted ("auto", "manual").
pub(crate) fn is_gated(details: &Value) -> bool {
    match &details["gated"] {
        Value::Bool(gated) => *gated,
        Value::String(_) => true,
        _ => false,
    }
}

/// How many times the repository's files were downloaded, as the hub
/// counts.
pub(crate) fn downloads(details: &Value) -> u64 {
    details["downloads"].as_u64().unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use libria_domain::Sha256;
    use serde_json::json;

    use super::*;

    const CHATML: &str =
        "{% for message in messages %}<|im_start|>{{ message.content }}{% endfor %}";

    fn file(name: &str, size_bytes: u64) -> ModelFile {
        ModelFile::new(
            name,
            size_bytes,
            Sha256::from_hex(&"ab".repeat(32)).unwrap(),
        )
        .unwrap()
    }

    fn present(source: &str, bos: Option<&str>, eos: Option<&str>) -> CatalogTemplate {
        CatalogTemplate::Present(ChatTemplate::new(source).with_special_tokens(bos, eos))
    }

    /// The files of a repository with two quantizations, a projector and a
    /// split model.
    fn files() -> Vec<ModelFile> {
        vec![
            file("README.md", 4_000),
            file("Qwen3.8-27B-Q4_K_M.gguf", 16_000),
            file("Qwen3.8-27B-Q8_0.gguf", 29_000),
            file("mmproj-F16.gguf", 900),
            file("Qwen3.8-27B-Uncensored-LoRA.gguf", 700),
            file("BF16/Qwen3.8-27B-BF16-00001-of-00002.gguf", 30_000),
            file("BF16/Qwen3.8-27B-BF16-00002-of-00002.gguf", 24_000),
        ]
    }

    fn gguf_details(total_file_size: u64, architecture: &str) -> Value {
        json!({
            "id": "unsloth/Qwen3.8-27B-GGUF",
            "downloads": 120_000,
            "gated": false,
            "gguf": {
                "total": 27_000_000_000_u64,
                "architecture": architecture,
                "context_length": 262_144,
                "chat_template": CHATML,
                "bos_token": "<|endoftext|>",
                "eos_token": "<|im_end|>",
                "totalFileSize": total_file_size,
            }
        })
    }

    #[test]
    fn the_summary_of_a_model_file_gives_the_facts_of_every_model() {
        for total_file_size in [16_000, 54_000] {
            let facts = gguf_facts(&gguf_details(total_file_size, "qwen35"), &files());

            assert_eq!(
                facts,
                RepositoryFacts {
                    architecture: Some("qwen35".to_owned()),
                    chat_template: present(CHATML, Some("<|endoftext|>"), Some("<|im_end|>")),
                    tensor_types: None,
                    quantization_method: None,
                    gated: false,
                },
                "{total_file_size}"
            );
        }
    }

    #[test]
    fn the_summary_of_a_companion_file_says_nothing_known_of_the_models() {
        let by_size = gguf_facts(&gguf_details(900, "clip"), &files());
        let by_architecture = gguf_facts(&gguf_details(123, "clip"), &files());
        let adapter = gguf_facts(&gguf_details(700, "qwen35"), &files());

        for facts in [by_size, by_architecture, adapter] {
            assert_eq!(facts.architecture, None);
            assert_eq!(facts.chat_template, CatalogTemplate::Unknown);
        }
    }

    #[test]
    fn a_summary_of_a_file_not_found_still_gives_its_facts() {
        let facts = gguf_facts(&gguf_details(1, "qwen35"), &files());

        assert_eq!(facts.architecture.as_deref(), Some("qwen35"));
    }

    #[test]
    fn a_summary_without_a_template_says_the_models_have_none() {
        let mut details = gguf_details(16_000, "llama");
        details["gguf"]
            .as_object_mut()
            .unwrap()
            .remove("chat_template");

        let facts = gguf_facts(&details, &files());

        assert_eq!(facts.chat_template, CatalogTemplate::Absent);
    }

    #[test]
    fn without_a_summary_or_its_architecture_nothing_is_known() {
        let none = json!({ "id": "someone/Model-GGUF", "gated": false });
        let mut no_architecture = gguf_details(16_000, "llama");
        no_architecture["gguf"]
            .as_object_mut()
            .unwrap()
            .remove("architecture");

        for details in [none, no_architecture] {
            let facts = gguf_facts(&details, &files());
            assert_eq!(facts.architecture, None);
            assert_eq!(facts.chat_template, CatalogTemplate::Unknown);
        }
    }

    #[test]
    fn a_gated_repository_is_told_by_how_access_is_granted() {
        assert!(!is_gated(&json!({ "gated": false })));
        assert!(is_gated(&json!({ "gated": "auto" })));
        assert!(is_gated(&json!({ "gated": "manual" })));
        assert!(!is_gated(&json!({})));
        assert!(gguf_facts(&json!({ "gated": "manual" }), &files()).gated);
    }

    fn safetensors_details() -> Value {
        json!({
            "id": "Qwen/Qwen2.5-0.5B-Instruct",
            "downloads": 3_000_000,
            "gated": false,
            "config": {
                "architectures": ["Qwen2ForCausalLM"],
                "model_type": "qwen2",
                "tokenizer_config": {
                    "bos_token": null,
                    "eos_token": "<|im_end|>",
                    "chat_template": CHATML,
                }
            },
            "safetensors": { "parameters": { "BF16": 494_032_768 }, "total": 494_032_768 }
        })
    }

    #[test]
    fn a_safetensors_model_s_facts_come_from_its_configuration() {
        let facts = safetensors_facts(&safetensors_details(), TemplateFile::NotThere);

        assert_eq!(
            facts,
            RepositoryFacts {
                architecture: Some("qwen2".to_owned()),
                chat_template: present(CHATML, None, Some("<|im_end|>")),
                tensor_types: Some(vec!["BF16".to_owned()]),
                quantization_method: None,
                gated: false,
            }
        );
    }

    #[test]
    fn compressed_weights_name_their_method_and_types() {
        let details = json!({
            "gated": false,
            "config": {
                "model_type": "deepseek_v32",
                "quantization_config": { "quant_method": "fp8" },
                "tokenizer_config": {
                    "bos_token": {
                        "__type": "AddedToken",
                        "content": "<｜begin▁of▁sentence｜>",
                        "lstrip": false
                    },
                    "eos_token": { "__type": "AddedToken", "content": "<｜end▁of▁sentence｜>" }
                }
            },
            "safetensors": {
                "parameters": { "F8_E4M3": 681_408_069_632_u64, "BF16": 3_946_184_704_u64, "F32": 1_075_456 }
            }
        });

        let facts = safetensors_facts(&details, TemplateFile::NotThere);

        assert_eq!(facts.quantization_method.as_deref(), Some("fp8"));
        assert_eq!(
            facts.tensor_types,
            Some(vec![
                "BF16".to_owned(),
                "F32".to_owned(),
                "F8_E4M3".to_owned()
            ])
        );
        assert_eq!(facts.chat_template, CatalogTemplate::Absent);
    }

    #[test]
    fn the_template_file_takes_precedence_and_one_unread_is_not_known() {
        let read = safetensors_facts(
            &safetensors_details(),
            TemplateFile::Read("{{ messages }}".to_owned()),
        );
        let unread = safetensors_facts(&safetensors_details(), TemplateFile::Unreadable);

        assert_eq!(
            read.chat_template,
            present("{{ messages }}", None, Some("<|im_end|>"))
        );
        assert_eq!(unread.chat_template, CatalogTemplate::Unknown);
    }

    #[test]
    fn of_several_named_templates_the_default_one_is_taken() {
        let mut details = safetensors_details();
        details["config"]["tokenizer_config"]["chat_template"] = json!([
            { "name": "tool_use", "template": "{{ tools }}" },
            { "name": "default", "template": CHATML }
        ]);

        let facts = safetensors_facts(&details, TemplateFile::NotThere);

        assert_eq!(
            facts.chat_template,
            present(CHATML, None, Some("<|im_end|>"))
        );
    }

    #[test]
    fn without_a_configuration_nothing_is_known_of_the_model() {
        let facts = safetensors_facts(&json!({ "gated": "auto" }), TemplateFile::NotThere);

        assert_eq!(facts.architecture, None);
        assert_eq!(facts.chat_template, CatalogTemplate::Unknown);
        assert_eq!(facts.tensor_types, None);
        assert!(facts.gated);
    }

    #[test]
    fn the_downloads_are_read_from_the_details() {
        assert_eq!(downloads(&safetensors_details()), 3_000_000);
        assert_eq!(downloads(&json!({})), 0);
    }
}
