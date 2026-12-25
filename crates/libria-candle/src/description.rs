use libria_application::ports::EngineDescription;
use libria_domain::{ChatTemplate, EngineAbilities, ModelFormat};

use crate::architecture::{LOADED_DTYPE, NETWORK_CLASSES, SUPPORTED_ARCHITECTURES};
use crate::chat_template::ChatTemplate as JinjaTemplate;
use crate::families::FAMILIES;
use crate::memory::count;

/// What this crate's candle engine can run, for the application to judge
/// a safetensors model before it is downloaded or loaded. It loads
/// nothing and costs nothing to build.
#[derive(Debug, Clone, Copy, Default)]
pub struct CandleDescription;

/// The engine, as reports name it. A test keeps it in step with the
/// version built.
const ENGINE: &str = "candle 0.11.1";

/// The types of numbers candle reads in safetensors weights and turns into
/// the F16 the engine computes with, as the format names them. A test
/// loads one number of each.
const TENSOR_TYPES: &[&str] = &[
    "U8", "U16", "U32", "I16", "I32", "I64", "BF16", "F16", "F32", "F64", "F8_E4M3",
];

impl CandleDescription {
    /// The description of this crate's engine.
    pub fn new() -> Self {
        Self
    }
}

impl EngineDescription for CandleDescription {
    fn abilities(&self) -> EngineAbilities {
        let strings = |items: &[&str]| items.iter().map(|item| (*item).to_owned()).collect();
        EngineAbilities {
            format: ModelFormat::Safetensors,
            engine: ENGINE.to_owned(),
            chat_architectures: strings(SUPPORTED_ARCHITECTURES),
            // The engine runs a closed list: it knows no other architecture.
            not_chat_architectures: Vec::new(),
            network_classes: strings(NETWORK_CLASSES),
            tensor_types: strings(TENSOR_TYPES),
            tensor_type_numbers: Vec::new(),
            // The engine reads plain floats only.
            quantization_methods: Vec::new(),
            // A model of another family may need F32 too, which is only known
            // once it is loaded.
            loaded_number_bytes: Some(count(LOADED_DTYPE.size_in_bytes())),
            loaded_number_bytes_of: FAMILIES
                .iter()
                .filter(|family| family.dtype != LOADED_DTYPE)
                .map(|family| {
                    let bytes = count(family.dtype.size_in_bytes());
                    (family.model_type.to_owned(), bytes)
                })
                .collect(),
        }
    }

    /// Whether minijinja, set up as the engine sets it up, compiles the
    /// template and lays out a one-message conversation with it: the check
    /// the engine makes when the model loads. It never lacks anything to try
    /// it.
    fn accepts_chat_template(&self, template: &ChatTemplate) -> Option<bool> {
        let compiled = JinjaTemplate::from_source(
            template.source().to_owned(),
            template.bos_token().map(str::to_owned),
            template.eos_token().map(str::to_owned),
        );
        Some(compiled.is_ok())
    }
}

#[cfg(test)]
mod tests {
    use std::process::Command;

    use candle_core::{DType, Device};

    use super::*;

    mod contract {
        use super::*;

        libria_application::engine_description_contract!(
            CandleDescription::new,
            ModelFormat::Safetensors
        );
    }

    fn accepts(template: ChatTemplate) -> bool {
        CandleDescription::new().accepts_chat_template(&template) == Some(true)
    }

    /// The version of candle-core this crate is built with, as `cargo
    /// metadata` gives it.
    fn candle_version() -> String {
        let output = Command::new(env!("CARGO"))
            .args(["metadata", "--format-version", "1", "--offline"])
            .current_dir(env!("CARGO_MANIFEST_DIR"))
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        let metadata: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        let package = metadata["packages"]
            .as_array()
            .unwrap()
            .iter()
            .find(|package| package["name"] == "candle-core")
            .unwrap()
            .clone();
        package["version"].as_str().unwrap().to_owned()
    }

    /// The bytes of a safetensors file holding one number of `dtype`, as
    /// the format names it, `size` bytes long and all zeroes.
    fn one_number(dtype: &str, size: usize) -> Vec<u8> {
        let mut header =
            format!(r#"{{"n":{{"dtype":"{dtype}","shape":[1],"data_offsets":[0,{size}]}}}}"#);
        // The format pads its header to a multiple of eight bytes.
        while header.len() % 8 != 0 {
            header.push(' ');
        }
        let mut bytes = u64::try_from(header.len()).unwrap().to_le_bytes().to_vec();
        bytes.extend(header.as_bytes());
        bytes.extend(vec![0; size]);
        bytes
    }

    /// Whether candle reads a number of `dtype`, `size` bytes long, and
    /// turns it into F16.
    fn reads_as_f16(dtype: &str, size: usize) -> bool {
        candle_core::safetensors::load_buffer(&one_number(dtype, size), &Device::Cpu)
            .and_then(|tensors| tensors["n"].to_dtype(DType::F16))
            .is_ok()
    }

    /// How many bytes a number of `dtype` takes.
    fn size_of(dtype: &str) -> usize {
        match dtype {
            "BOOL" | "U8" | "I8" | "F8_E4M3" | "F8_E5M2" => 1,
            "U16" | "I16" | "F16" | "BF16" => 2,
            "U32" | "I32" | "F32" => 4,
            "U64" | "I64" | "F64" => 8,
            other => panic!("no size known for {other}"),
        }
    }

    #[test]
    fn the_engine_is_named_after_the_version_built() {
        assert_eq!(ENGINE, format!("candle {}", candle_version()));
    }

    #[test]
    fn every_tensor_type_listed_is_read_and_turned_into_f16() {
        for dtype in TENSOR_TYPES {
            assert!(reads_as_f16(dtype, size_of(dtype)), "{dtype}");
        }
    }

    #[test]
    fn the_types_left_out_are_not_read() {
        for dtype in ["BOOL", "I8", "F8_E5M2", "U64"] {
            assert!(!TENSOR_TYPES.contains(&dtype), "{dtype}");
            assert!(!reads_as_f16(dtype, size_of(dtype)), "{dtype}");
        }
    }

    #[test]
    fn the_abilities_list_the_architectures_the_engine_runs() {
        let abilities = CandleDescription::new().abilities();

        assert_eq!(abilities.chat_architectures, SUPPORTED_ARCHITECTURES);
        assert!(abilities.not_chat_architectures.is_empty());
        assert!(abilities.quantization_methods.is_empty());
    }

    #[test]
    fn the_abilities_name_the_class_of_network_that_writes_text_in_each_family() {
        let abilities = CandleDescription::new().abilities();

        for class in ["Qwen2ForCausalLM", "Mistral3ForConditionalGeneration"] {
            assert!(abilities.network_classes.iter().any(|name| name == class));
        }
        assert_eq!(
            abilities.network_classes.len(),
            abilities.chat_architectures.len()
        );
    }

    #[test]
    fn a_number_of_the_weights_takes_two_bytes_once_loaded() {
        // F16, whatever the type it is stored in.
        let abilities = CandleDescription::new().abilities();

        assert_eq!(abilities.loaded_number_bytes, Some(2));
        assert_eq!(
            abilities.loaded_weights_bytes(4_000, Some(1_000), Some("qwen2")),
            2_000,
            "a thousand F32 numbers"
        );
    }

    #[test]
    fn the_numbers_of_gemma_take_four_bytes() {
        let abilities = CandleDescription::new().abilities();
        let loaded = |name| abilities.loaded_weights_bytes(2_000, Some(1_000), Some(name));

        assert_eq!(loaded("gemma2"), 4_000);
        assert_eq!(loaded("gemma3_text"), 4_000);
        assert_eq!(loaded("mistral"), 2_000);
    }

    #[test]
    fn a_template_minijinja_does_not_compile_is_refused() {
        assert!(!accepts(ChatTemplate::new("{% for message in messages %}")));
    }

    #[test]
    fn a_template_that_writes_the_special_tokens_it_is_given_is_accepted() {
        let llama3 =
            "{{ bos_token + '<|start_header_id|>' + messages[0].role + '<|end_header_id|>' }}";

        assert!(accepts(
            ChatTemplate::new(llama3).with_special_tokens(Some("<|begin_of_text|>"), None)
        ));
    }

    #[test]
    fn a_template_the_built_in_formats_of_llama_cpp_do_not_know_is_accepted() {
        let gemma4 = "{% for message in messages %}<|turn>{{ message.role }}\n\
            {{ message.content }}<turn|>{% endfor %}";

        assert!(accepts(ChatTemplate::new(gemma4)));
    }
}
