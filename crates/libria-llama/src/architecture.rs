//! The architectures of the llama.cpp built into this crate, as a GGUF
//! file names them (`general.architecture`). llama.cpp has no function
//! that lists them: the lists below are kept in step with its sources by
//! a test, which fails when an update of llama-cpp-2 brings one not yet
//! sorted into either list.

/// The architectures of the chat models this engine runs: what a
/// catalogue compares a GGUF repository's architecture with, before
/// anything is downloaded.
// In the order of llama.cpp's own table (`LLM_ARCH_NAMES`), so that an
// update compares line by line.
pub const SUPPORTED_ARCHITECTURES: &[&str] = &[
    "llama",
    "llama4",
    "deci",
    "falcon",
    "grok",
    "gpt2",
    "gptj",
    "gptneox",
    "mpt",
    "baichuan",
    "starcoder",
    "refact",
    "bloom",
    "stablelm",
    "qwen",
    "qwen2",
    "qwen2moe",
    "qwen2vl",
    "qwen3",
    "qwen3moe",
    "qwen3next",
    "qwen3vl",
    "qwen3vlmoe",
    "qwen35",
    "qwen35moe",
    "qwen4exp",
    "phi2",
    "phi3",
    "phimoe",
    "plamo",
    "plamo2",
    "plamo3",
    "codeshell",
    "orion",
    "internlm2",
    "minicpm",
    "minicpm3",
    "gemma",
    "gemma2",
    "gemma3",
    "gemma3n",
    "gemma4",
    "starcoder2",
    "mamba",
    "mamba2",
    "maple",
    "jamba",
    "falcon-h1",
    "xverse",
    "command-r",
    "cohere2",
    "cohere2moe",
    "dbrx",
    "olmo",
    "olmo2",
    "olmoe",
    "muse-glimmer",
    "openelm",
    "arctic",
    "deepseek",
    "deepseek2",
    "deepseek32",
    "deepseek4",
    "chatglm",
    "glm4",
    "glm4moe",
    "glm-dsa",
    "bitnet",
    "jais",
    "jais2",
    "nemotron",
    "nemotron_h",
    "nemotron_h_moe",
    "exaone",
    "exaone4",
    "exaone-moe",
    "rwkv6",
    "rwkv6qwen2",
    "rwkv7",
    "arwkv7",
    "granite",
    "granitemoe",
    "granitehybrid",
    "graniteswitch",
    "granite_swa",
    "chameleon",
    "plm",
    "bailingmoe",
    "bailingmoe2",
    "bailingmoe3",
    "dots1",
    "dots3note",
    "arcee",
    "afmoe",
    "laguna",
    "ernie4_5",
    "ernie4_5-moe",
    "hunyuan-moe",
    "hunyuan-dense",
    "hunyuan_vl",
    "hy_v3",
    "hy_v4",
    "smollm3",
    "gpt-oss",
    "lfm2",
    "lfm2moe",
    "smallthinker",
    "seed_oss",
    "grovemoe",
    "apertus",
    "minimax-01",
    "hrm_text",
    "minimax-m2",
    "minimax-m3",
    "cogvlm",
    "pangu-embedded",
    "mistral3",
    "mistral4",
    "mimo2",
    "step35",
    "spark2_5",
    "maincoder",
    "kimi-linear",
    "kimi-k3",
    "glm5-next",
    "talkie",
    "mellum",
    "nanbeige",
];

/// The architectures llama.cpp knows but LibrIA cannot chat with: text
/// and image encoders, embedding models and rerankers, speech, OCR, draft
/// models that only help another model write, and text diffusion models,
/// which do not write a reply one token after the other.
pub const NOT_CHAT_ARCHITECTURES: &[&str] = &[
    // An image projector, which goes with a vision model.
    "clip",
    // Encoders, embedding models and rerankers.
    "bert",
    "modern-bert",
    "nomic-bert",
    "nomic-bert-moe",
    "neo-bert",
    "jina-bert-v2",
    "jina-bert-v3",
    "eurobert",
    "clef",
    "gemma-embedding",
    "llama-embed",
    "t5encoder",
    // An encoder and a decoder: this engine runs no encoder.
    "t5",
    // Speech.
    "wavtokenizer-dec",
    "qwen3tts",
    "pockettts",
    // OCR: reads the text of an image, which LibrIA does not send.
    "deepseek2-ocr",
    "paddleocr",
    // Drafts that help another model write faster.
    "gemma4-assistant",
    "eagle3",
    "dflash",
    // Text diffusion: the whole reply at once, refined step by step.
    "dream",
    "llada",
    "llada-moe",
    "rnd1",
];

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::path::PathBuf;
    use std::process::Command;

    use super::*;

    /// The folder of the llama-cpp-sys-2 crate this one is built with, as
    /// `cargo metadata` gives it.
    fn llama_cpp_sys_folder() -> PathBuf {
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
            .find(|package| package["name"] == "llama-cpp-sys-2")
            .expect("llama-cpp-sys-2 is not among the dependencies");
        let manifest = PathBuf::from(package["manifest_path"].as_str().unwrap());
        manifest.parent().unwrap().to_owned()
    }

    /// The architecture names of the built-in llama.cpp: those of its
    /// `LLM_ARCH_NAMES` table, but the one it gives an unknown architecture.
    fn llama_cpp_architectures() -> BTreeSet<String> {
        let source = llama_cpp_sys_folder().join("llama.cpp/src/llama-arch.cpp");
        let text = std::fs::read_to_string(&source).unwrap();
        let start = text
            .find("LLM_ARCH_NAMES = {")
            .expect("no LLM_ARCH_NAMES table");
        let table = &text[start..];
        let end = table.find("};").unwrap();
        table[..end]
            .lines()
            .filter(|line| !line.contains("LLM_ARCH_UNKNOWN"))
            .filter_map(|line| line.split('"').nth(1))
            .map(str::to_owned)
            .collect()
    }

    #[test]
    fn every_architecture_of_the_built_in_llama_cpp_is_in_one_list() {
        let known = llama_cpp_architectures();
        let listed: BTreeSet<String> = SUPPORTED_ARCHITECTURES
            .iter()
            .chain(NOT_CHAT_ARCHITECTURES)
            .map(|name| (*name).to_owned())
            .collect();

        let unlisted: Vec<_> = known.difference(&listed).collect();
        let gone: Vec<_> = listed.difference(&known).collect();
        assert!(
            unlisted.is_empty() && gone.is_empty(),
            "to sort into a list: {unlisted:?}; no longer in llama.cpp: {gone:?}"
        );
    }

    #[test]
    fn no_architecture_is_in_both_lists() {
        let both: Vec<_> = SUPPORTED_ARCHITECTURES
            .iter()
            .filter(|name| NOT_CHAT_ARCHITECTURES.contains(name))
            .collect();

        assert!(both.is_empty(), "{both:?}");
    }
}
