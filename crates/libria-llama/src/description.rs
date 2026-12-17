use std::ffi::{CStr, CString};

use libria_application::ports::EngineDescription;
use libria_domain::{ChatTemplate, EngineAbilities, ModelFormat};

use crate::architecture::{NOT_CHAT_ARCHITECTURES, SUPPORTED_ARCHITECTURES};

/// What the llama.cpp built into this crate can run, for the application
/// to judge a GGUF model before it is downloaded or loaded. It loads
/// nothing and costs nothing to build.
#[derive(Debug, Clone, Copy, Default)]
pub struct LlamaDescription;

/// The engine, as reports name it: llama.cpp has no version of its own in
/// the sources llama-cpp-2 bundles, so the crate's version stands for it.
/// A test keeps it in step with the version built.
const ENGINE: &str = "llama.cpp (llama-cpp-2 0.1.161)";

/// The types of numbers the built-in ggml reads in GGUF weights, as it
/// names them (`GGML_TYPE_…`), in the order of its `ggml_type` enum,
/// without those whose support was removed. A test keeps them in step
/// with its sources.
const TENSOR_TYPES: &[&str] = &[
    "F32", "F16", "Q4_0", "Q4_1", "Q5_0", "Q5_1", "Q8_0", "Q8_1", "Q2_K", "Q3_K", "Q4_K", "Q5_K",
    "Q6_K", "Q8_K", "IQ2_XXS", "IQ2_XS", "IQ3_XXS", "IQ1_S", "IQ4_NL", "IQ3_S", "IQ2_S", "IQ4_XS",
    "I8", "I16", "I32", "I64", "F64", "IQ1_M", "BF16", "TQ1_0", "TQ2_0", "MXFP4", "NVFP4", "Q1_0",
    "Q2_0",
];

impl LlamaDescription {
    /// The description of this crate's engine.
    pub fn new() -> Self {
        Self
    }
}

impl EngineDescription for LlamaDescription {
    fn abilities(&self) -> EngineAbilities {
        let strings = |items: &[&str]| items.iter().map(|item| (*item).to_owned()).collect();
        EngineAbilities {
            format: ModelFormat::Gguf,
            engine: ENGINE.to_owned(),
            chat_architectures: strings(SUPPORTED_ARCHITECTURES),
            not_chat_architectures: strings(NOT_CHAT_ARCHITECTURES),
            tensor_types: strings(TENSOR_TYPES),
            // GGUF files hold their compressed types themselves.
            quantization_methods: Vec::new(),
        }
    }

    /// Whether llama.cpp's built-in template engine recognises the
    /// template, which it does by markers in its text, and lays out a
    /// one-message conversation with it: the check the engine makes when
    /// the model loads (chat.rs).
    fn accepts_chat_template(&self, template: &ChatTemplate) -> bool {
        // A NUL character would end the text early for llama.cpp, which
        // would judge another template than the model's.
        CString::new(template.source()).is_ok_and(|source| built_in_engine_applies(&source))
    }
}

/// Whether llama.cpp's `llama_chat_apply_template` lays out a one-message
/// conversation with the template `source`. The function takes no model:
/// it finds the format by the template's markers, then writes the
/// conversation in it. Only its answer is read, not the text it writes.
#[allow(unsafe_code)]
fn built_in_engine_applies(source: &CStr) -> bool {
    let message = llama_cpp_sys_2::llama_chat_message {
        role: c"user".as_ptr(),
        content: c"Hello".as_ptr(),
    };
    // SAFETY: every pointer is valid for the whole call and points to text
    // ending with a NUL character: `source` is borrowed, the role and the
    // content are static. llama.cpp copies them into strings of its own and
    // keeps none once it returns. Given no buffer and a length of 0, it
    // writes nothing and returns the length of the conversation it laid
    // out, or a negative number when it cannot. It reads no global state:
    // it needs neither a loaded model nor the backend's initialisation.
    let written = unsafe {
        llama_cpp_sys_2::llama_chat_apply_template(
            source.as_ptr(),
            &message,
            1,
            true,
            std::ptr::null_mut(),
            0,
        )
    };
    written >= 0
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_dependencies;

    mod contract {
        use super::*;

        libria_application::engine_description_contract!(LlamaDescription::new, ModelFormat::Gguf);
    }

    fn accepts(source: &str) -> bool {
        LlamaDescription::new().accepts_chat_template(&ChatTemplate::new(source))
    }

    /// The types of the built-in ggml's `ggml_type` enum, but the count
    /// that ends it; those whose support was removed are commented out.
    fn ggml_types() -> Vec<String> {
        let header =
            test_dependencies::folder("llama-cpp-sys-2").join("llama.cpp/ggml/include/ggml.h");
        let text = std::fs::read_to_string(&header).unwrap();
        let start = text.find("enum ggml_type {").expect("no ggml_type enum");
        let body = &text[start..];
        let end = body.find("GGML_TYPE_COUNT").unwrap();
        body[..end]
            .lines()
            .map(str::trim_start)
            .filter_map(|line| line.strip_prefix("GGML_TYPE_"))
            .filter_map(|line| line.split_whitespace().next())
            .map(str::to_owned)
            .collect()
    }

    #[test]
    fn the_tensor_types_are_those_of_the_built_in_ggml() {
        let listed: Vec<String> = TENSOR_TYPES.iter().map(|name| (*name).to_owned()).collect();

        assert_eq!(listed, ggml_types());
    }

    #[test]
    fn the_engine_is_named_after_the_version_built() {
        let version = test_dependencies::version("llama-cpp-2");

        assert_eq!(ENGINE, format!("llama.cpp (llama-cpp-2 {version})"));
        assert_eq!(test_dependencies::version("llama-cpp-sys-2"), version);
    }

    #[test]
    fn the_abilities_list_the_architectures_of_this_crate() {
        let abilities = LlamaDescription::new().abilities();

        assert_eq!(abilities.chat_architectures, SUPPORTED_ARCHITECTURES);
        assert_eq!(abilities.not_chat_architectures, NOT_CHAT_ARCHITECTURES);
        assert!(abilities.quantization_methods.is_empty());
    }

    #[test]
    fn templates_the_built_in_engine_knows_are_accepted() {
        let llama3 = "{% set loop_messages = messages %}{% for message in loop_messages %}\
            {% set content = '<|start_header_id|>' + message['role'] + '<|end_header_id|>\\n\\n'\
            + message['content'] | trim + '<|eot_id|>' %}{{ content }}{% endfor %}\
            {% if add_generation_prompt %}{{ '<|start_header_id|>assistant<|end_header_id|>\\n\\n' }}{% endif %}";
        let gemma = "{% for message in messages %}{{ '<start_of_turn>' + message['role'] + '\\n' \
            + message['content'] | trim + '<end_of_turn>\\n' }}{% endfor %}";
        let mistral = "{{ bos_token }}{% for message in messages %}{{ '[INST] ' + message['content'] \
            + ' [/INST]' }}{% endfor %}";

        for template in [llama3, gemma, mistral] {
            assert!(accepts(template), "{template}");
        }
    }

    #[test]
    fn templates_whose_markers_the_built_in_engine_does_not_know_are_refused() {
        // Inkling 2 and Gemma 4 mark their turns in ways llama.cpp's
        // built-in engine has no format for.
        let inkling = "{% for message in messages %}<|message_{{ message.role }}|>\
            {{ message.content }}<|message_end|>{% endfor %}";
        let gemma4 = "{% for message in messages %}<|turn>{{ message.role }}\\n\
            {{ message.content }}<turn|>{% endfor %}";

        assert!(!accepts(inkling));
        assert!(!accepts(gemma4));
    }

    #[test]
    fn a_template_holding_a_nul_character_is_refused() {
        assert!(!accepts("<|im_start|>\0"));
    }
}
