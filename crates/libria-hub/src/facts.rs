use libria_domain::{CatalogTemplate, ChatTemplate, FormatFacts, RepositoryFacts, RepositoryId};
use serde::Deserialize;
use serde_json::{Map, Value};

/// What the hub says of a repository's models: the fields its API gives
/// when asked for them by name (`expand`), [`RepositoryDetails::FIELDS`].
/// Kept as JSON, since they vary in form: one odd repository must not spoil
/// a whole page of a search.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct RepositoryDetails {
    /// `false`, or how access is granted ("auto", "manual").
    #[serde(default)]
    gated: Value,
    /// What the hub read in one of its GGUF files.
    #[serde(default)]
    gguf: Value,
    /// Its `config.json`, with the tokenizer's configuration and its chat
    /// template file.
    #[serde(default)]
    config: Value,
    /// What the hub read in its safetensors files.
    #[serde(default)]
    safetensors: Value,
    /// The models its publisher says it comes from, and how.
    #[serde(default, rename = "baseModels")]
    base_models: Value,
}

/// The architecture of the vision projectors that go with the models that
/// see images.
const PROJECTOR: &str = "clip";

/// The file of a safetensors model that holds its chat template, when the
/// tokenizer's configuration does not.
const TEMPLATE_FILE: &str = "chat_template.jinja";

/// The type Apple's MLX packs the weights it compresses in. No plain model
/// holds any: none of some 1,900 looked at on 2026-12-24.
const MLX_PACKED: &str = "U32";

impl RepositoryDetails {
    /// The fields to ask the hub for.
    pub const FIELDS: [&str; 5] = ["gated", "gguf", "config", "safetensors", "baseModels"];

    /// The facts of the models of a repository holding the files
    /// `file_names`.
    pub fn facts(&self, file_names: &[String]) -> RepositoryFacts {
        RepositoryFacts {
            quantized_from: self.quantized_from(),
            gated: match &self.gated {
                Value::Bool(gated) => *gated,
                Value::String(_) => true,
                _ => false,
            },
            gguf: self.gguf_facts(),
            safetensors: self.safetensors_facts(file_names),
        }
    }

    /// The model the repository holds a compressed version of, by its
    /// publisher's word.
    fn quantized_from(&self) -> Option<RepositoryId> {
        if self.base_models["relation"] != "quantized" {
            return None;
        }
        RepositoryId::new(self.base_models["models"][0]["id"].as_str()?).ok()
    }

    /// The facts of the repository's GGUF models. The hub sums up one GGUF
    /// file of the repository, or the parts of one split model, and tells
    /// its size: the domain says whether it stands for the models. A
    /// projector never does, and a summary that names no architecture says
    /// nothing known of the template either. The hub does not give a GGUF
    /// file's tensor types.
    fn gguf_facts(&self) -> FormatFacts {
        let summary = &self.gguf;
        let architecture = summary["architecture"].as_str();
        let Some(architecture) = architecture.filter(|name| *name != PROJECTOR) else {
            return FormatFacts::default();
        };
        FormatFacts {
            architecture: Some(architecture.to_owned()),
            chat_template: template_of(
                summary["chat_template"].as_str(),
                &summary["bos_token"],
                &summary["eos_token"],
            ),
            described_bytes: summary["totalFileSize"].as_u64(),
            ..FormatFacts::default()
        }
    }

    /// The facts of the repository's safetensors model. Its own template
    /// file, which the hub gives with the configuration, takes precedence
    /// over the template of `tokenizer_config.json`, as it does in the
    /// engine; one the hub does not give (a gated repository's) is not
    /// known. A configuration that names no architecture does not say that
    /// the model has no template either.
    fn safetensors_facts(&self, file_names: &[String]) -> FormatFacts {
        let config = &self.config;
        let tokenizer = &config["tokenizer_config"];
        let architecture = config["model_type"].as_str();
        let template_file = config["chat_template_jinja"].as_str();
        let source = template_file.or_else(|| default_template(&tokenizer["chat_template"]));
        let unread = template_file.is_none() && file_names.iter().any(|name| name == TEMPLATE_FILE);
        let chat_template = if unread || (source.is_none() && architecture.is_none()) {
            CatalogTemplate::Unknown
        } else {
            template_of(source, &tokenizer["bos_token"], &tokenizer["eos_token"])
        };
        let numbers = self.safetensors["parameters"].as_object();
        let quantization_method = self.compression();
        FormatFacts {
            architecture: architecture.map(str::to_owned),
            network_class: config["architectures"][0].as_str().map(str::to_owned),
            chat_template,
            tensor_types: numbers.map(|types| types.keys().cloned().collect()),
            // The hub counts those of compressed weights its own way.
            weight_count: numbers.filter(|_| quantization_method.is_none()).map(sum),
            quantization_method,
            described_bytes: None,
        }
    }

    /// How the safetensors weights are compressed, or `None` for plain ones:
    /// the method the configuration names, for the whole model or the text
    /// model inside it. Failing that, some models only show it by the numbers
    /// their weights are packed in, whole ones, or by how many bits a weight
    /// takes: these then stand for its name.
    fn compression(&self) -> Option<String> {
        let config = &self.config;
        let declared = [
            &config["quantization_config"],
            &config["text_config"]["quantization_config"],
        ];
        let method = declared
            .iter()
            .find_map(|declared| declared["quant_method"].as_str());
        let bits = declared
            .iter()
            .find_map(|declared| declared["bits"].as_u64());
        method
            .or_else(|| self.packed_in())
            .map(str::to_owned)
            .or_else(|| bits.map(|bits| format!("{bits}-bit")))
    }

    /// What tells that the weights are packed in whole numbers: MLX's name
    /// for its own type, or the type most of them are in. A plain model may
    /// hold tables of whole numbers too, up to a third of all in small ones.
    fn packed_in(&self) -> Option<&str> {
        let numbers = self.safetensors["parameters"].as_object()?;
        if numbers.contains_key(MLX_PACKED) {
            return Some("mlx");
        }
        let most = sum(numbers) / 2;
        numbers
            .iter()
            .filter(|(name, _)| name.starts_with(['I', 'U']))
            .find(|(_, count)| count.as_u64().is_some_and(|count| count > most))
            .map(|(name, _)| name.as_str())
    }
}

/// How many numbers `counts` gives, over all their types. It comes from the
/// network: an absurd one must not overflow.
fn sum(counts: &Map<String, Value>) -> u64 {
    counts
        .values()
        .filter_map(Value::as_u64)
        .fold(0, u64::saturating_add)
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

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    const CHATML: &str =
        "{% for message in messages %}<|im_start|>{{ message.content }}{% endfor %}";

    /// The facts the hub's answer `details` gives, for a repository holding
    /// these files.
    fn facts(details: &Value, file_names: &[&str]) -> RepositoryFacts {
        let details: RepositoryDetails = serde_json::from_value(details.clone()).unwrap();
        let names: Vec<String> = file_names.iter().map(|name| (*name).to_owned()).collect();
        details.facts(&names)
    }

    fn present(source: &str, bos: Option<&str>, eos: Option<&str>) -> CatalogTemplate {
        CatalogTemplate::Present(ChatTemplate::new(source).with_special_tokens(bos, eos))
    }

    fn gguf_details(architecture: &str) -> Value {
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
                "totalFileSize": 16_000,
            }
        })
    }

    /// `details` without the `field` of its GGUF summary.
    fn without(mut details: Value, field: &str) -> Value {
        details["gguf"].as_object_mut().unwrap().remove(field);
        details
    }

    #[test]
    fn the_summary_of_a_gguf_file_gives_its_facts_and_its_size() {
        assert_eq!(
            facts(&gguf_details("qwen35"), &[]).gguf,
            FormatFacts {
                architecture: Some("qwen35".to_owned()),
                chat_template: present(CHATML, Some("<|endoftext|>"), Some("<|im_end|>")),
                described_bytes: Some(16_000),
                ..FormatFacts::default()
            }
        );
    }

    #[test]
    fn the_summary_of_a_projector_says_nothing_of_the_models() {
        let projector = without(gguf_details("clip"), "chat_template");

        assert_eq!(facts(&projector, &[]).gguf, FormatFacts::default());
    }

    #[test]
    fn a_summary_without_a_template_says_the_file_has_none() {
        let details = without(gguf_details("llama"), "chat_template");

        assert_eq!(
            facts(&details, &[]).gguf.chat_template,
            CatalogTemplate::Absent
        );
    }

    #[test]
    fn without_a_summary_or_its_architecture_nothing_is_known() {
        let none = json!({ "id": "someone/Model-GGUF", "gated": false });
        let no_architecture = without(gguf_details("llama"), "architecture");

        for details in [none, no_architecture] {
            assert_eq!(facts(&details, &[]), RepositoryFacts::default());
        }
    }

    #[test]
    fn a_gated_repository_is_told_by_how_access_is_granted() {
        let gated = |details: Value| facts(&details, &[]).gated;

        assert!(!gated(json!({ "gated": false })));
        assert!(gated(json!({ "gated": true })));
        assert!(gated(json!({ "gated": "auto" })));
        assert!(gated(json!({ "gated": "manual" })));
        assert!(!gated(json!({})));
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
        assert_eq!(
            facts(&safetensors_details(), &["config.json"]).safetensors,
            FormatFacts {
                architecture: Some("qwen2".to_owned()),
                network_class: Some("Qwen2ForCausalLM".to_owned()),
                chat_template: present(CHATML, None, Some("<|im_end|>")),
                tensor_types: Some(vec!["BF16".to_owned()]),
                weight_count: Some(494_032_768),
                ..FormatFacts::default()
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

        let facts = facts(&details, &[]).safetensors;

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

    /// The facts of a Qwen2 model whose weights hold these numbers, by type,
    /// and whose configuration says `quantization` of its compression.
    fn holding(parameters: &Value, quantization: &Value) -> FormatFacts {
        let mut details = safetensors_details();
        details["safetensors"] = json!({ "parameters": parameters });
        if !quantization.is_null() {
            details["config"]["quantization_config"] = quantization.clone();
        }
        facts(&details, &[]).safetensors
    }

    #[test]
    fn the_numbers_of_plain_weights_are_counted_whatever_their_types() {
        let weights = json!({ "F32": 1_000, "BF16": 30, "I64": 1 });

        let facts = holding(&weights, &Value::Null);

        assert_eq!(facts.weight_count, Some(1_031));
        assert_eq!(facts.quantization_method, None);
        let absurd = json!({ "F32": u64::MAX, "BF16": 1 });
        assert_eq!(holding(&absurd, &Value::Null).weight_count, Some(u64::MAX));
    }

    #[test]
    fn the_hub_s_count_of_compressed_weights_is_not_the_numbers_they_hold() {
        // It multiplies those of some methods, to give the original model's.
        let weights = json!({ "I32": 6_525_288_448_u64, "F16": 1_090_328_064_u64 });

        let facts = holding(&weights, &json!({ "bits": 4, "quant_method": "gptq" }));

        assert_eq!(facts.quantization_method.as_deref(), Some("gptq"));
        assert_eq!(facts.weight_count, None);
    }

    #[test]
    fn weights_packed_in_u32_are_mlx_s_which_names_no_method() {
        // mlx-community/Qwen2.5-Coder-7B-Instruct-4bit, whose configuration
        // the hub does not say to be compressed; others give the bits.
        let weights = json!({ "U32": 7_615_283_200_u64, "F16": 333_312 });

        for quantization in [Value::Null, json!({ "bits": 4 })] {
            let facts = holding(&weights, &quantization);

            assert_eq!(facts.quantization_method.as_deref(), Some("mlx"));
            assert_eq!(facts.weight_count, None);
        }
    }

    #[test]
    fn weights_mostly_in_whole_numbers_are_compressed_by_a_method_not_named() {
        // A BitNet model, then Pythia 70M, whose masks are whole numbers.
        let packed = json!({ "F32": 230_768_640, "BF16": 840_704, "U8": 3_692_298_240_u64 });
        let plain = json!({ "F16": 70_426_672, "U8": 25_165_824 });

        assert_eq!(
            holding(&packed, &Value::Null)
                .quantization_method
                .as_deref(),
            Some("U8")
        );
        assert_eq!(holding(&plain, &Value::Null).quantization_method, None);
    }

    #[test]
    fn a_method_not_named_goes_by_its_bits_when_the_weights_were_not_read() {
        let mut details = safetensors_details();
        details["safetensors"] = Value::Null;
        details["config"]["quantization_config"] = json!({ "bits": 4 });

        let facts = facts(&details, &[]).safetensors;

        assert_eq!(facts.quantization_method.as_deref(), Some("4-bit"));
    }

    #[test]
    fn a_model_that_wraps_a_text_model_goes_by_its_own_name_and_the_text_s_compression() {
        let details = json!({
            "config": {
                "architectures": ["LlavaForConditionalGeneration"],
                "model_type": "llava",
                "text_config": {
                    "model_type": "qwen2",
                    "quantization_config": { "quant_method": "compressed-tensors" }
                }
            }
        });

        let facts = facts(&details, &[]).safetensors;

        assert_eq!(facts.architecture.as_deref(), Some("llava"));
        assert_eq!(
            facts.network_class.as_deref(),
            Some("LlavaForConditionalGeneration")
        );
        assert_eq!(
            facts.quantization_method.as_deref(),
            Some("compressed-tensors")
        );
    }

    #[test]
    fn a_compressed_version_names_the_model_it_was_made_from() {
        let made_from = |relation: &str, id: &str| {
            let details = json!({
                "baseModels": { "relation": relation, "models": [{ "_id": "66e8", "id": id }] }
            });
            facts(&details, &[]).quantized_from
        };

        assert_eq!(
            made_from("quantized", "Qwen/Qwen2.5-7B-Instruct"),
            RepositoryId::new("Qwen/Qwen2.5-7B-Instruct").ok()
        );
        // Another model, trained further.
        assert_eq!(made_from("finetune", "Qwen/Qwen2.5-7B"), None);
        assert_eq!(made_from("quantized", "gpt2"), None);
    }

    #[test]
    fn the_template_file_takes_precedence_and_one_not_given_is_not_known() {
        let mut given = safetensors_details();
        given["config"]["chat_template_jinja"] = json!("{{ messages }}");

        assert_eq!(
            facts(&given, &["chat_template.jinja"])
                .safetensors
                .chat_template,
            present("{{ messages }}", None, Some("<|im_end|>"))
        );
        assert_eq!(
            facts(&safetensors_details(), &["chat_template.jinja"])
                .safetensors
                .chat_template,
            CatalogTemplate::Unknown
        );
    }

    #[test]
    fn of_several_named_templates_the_default_one_is_taken() {
        let mut details = safetensors_details();
        details["config"]["tokenizer_config"]["chat_template"] = json!([
            { "name": "tool_use", "template": "{{ tools }}" },
            { "name": "default", "template": CHATML }
        ]);

        assert_eq!(
            facts(&details, &[]).safetensors.chat_template,
            present(CHATML, None, Some("<|im_end|>"))
        );
    }

    #[test]
    fn without_a_configuration_nothing_is_known_of_the_model() {
        for details in [json!({}), json!({ "config": {} })] {
            assert_eq!(facts(&details, &[]).safetensors, FormatFacts::default());
        }
    }
}
