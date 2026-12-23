//! What the pinned llama.cpp can run, read in its sources: the
//! architectures it knows and the types of numbers it reads. Written to
//! engines/llama-server-capabilities.toml, which the adapter builds in.

use serde::Deserialize;

use crate::error::EngineToolError;
use crate::pins::LlamaCpp;

/// What llama.cpp's sources say of one build.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Extracted {
    /// Every architecture, in the order of llama.cpp's own table.
    pub architectures: Vec<String>,
    /// Every type of number with its number in GGUF files, in order.
    pub tensor_types: Vec<(String, u32)>,
    /// `GGML_TYPE_COUNT`: one more than the highest number. Not how many
    /// types there are: the numbers have holes.
    pub tensor_type_count: u32,
}

/// Which architectures chat: a person's judgement, kept from one build to
/// the next.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
pub struct Sorting {
    /// Those of chat models.
    #[serde(default)]
    pub chat_architectures: Vec<String>,
    /// Those of models that do not chat.
    #[serde(default)]
    pub not_chat_architectures: Vec<String>,
}

/// Reads the sources `llama-arch.cpp` and `ggml.h`.
pub fn extract(llama_arch: &str, ggml: &str) -> Result<Extracted, EngineToolError> {
    let (tensor_types, tensor_type_count) = tensor_types(ggml)?;
    Ok(Extracted {
        architectures: architectures(llama_arch)?,
        tensor_types,
        tensor_type_count,
    })
}

/// The names of the `LLM_ARCH_NAMES` table, but the one llama.cpp gives an
/// architecture it does not know.
fn architectures(llama_arch: &str) -> Result<Vec<String>, EngineToolError> {
    let table = block(llama_arch, "LLM_ARCH_NAMES = {")?;
    let names: Vec<String> = table
        .lines()
        .filter(|line| !line.contains("LLM_ARCH_UNKNOWN"))
        .filter_map(|line| line.split('"').nth(1))
        .map(str::to_owned)
        .collect();
    if names.is_empty() {
        return Err(EngineToolError::Source(
            "LLM_ARCH_NAMES is empty".to_owned(),
        ));
    }
    Ok(names)
}

/// The types of the `ggml_type` enum with their numbers, and the count
/// that ends it. The types whose support was removed are commented out.
fn tensor_types(ggml: &str) -> Result<(Vec<(String, u32)>, u32), EngineToolError> {
    let mut types = Vec::new();
    for line in block(ggml, "enum ggml_type {")?.lines() {
        let Some(entry) = line.trim_start().strip_prefix("GGML_TYPE_") else {
            continue;
        };
        let (name, number) = entry
            .split_once('=')
            .and_then(|(name, rest)| {
                let number = rest.split(',').next()?.trim().parse().ok()?;
                Some((name.trim(), number))
            })
            .ok_or_else(|| EngineToolError::Source(format!("no number in {line:?}")))?;
        if name == "COUNT" {
            return Ok((types, number));
        }
        types.push((name.to_owned(), number));
    }
    Err(EngineToolError::Source("no GGML_TYPE_COUNT".to_owned()))
}

/// What is between `start`, the end of which opens a block, and the first
/// line that closes one.
fn block<'source>(source: &'source str, start: &str) -> Result<&'source str, EngineToolError> {
    source
        .split_once(start)
        .and_then(|(_, rest)| rest.split_once("};"))
        .map(|(block, _)| block)
        .ok_or_else(|| EngineToolError::Source(format!("no block {start:?}")))
}

/// The sorting kept in the capabilities written before.
pub fn sorting(text: &str) -> Result<Sorting, EngineToolError> {
    toml::from_str(text).map_err(|error| EngineToolError::Invalid(error.to_string()))
}

/// The text of the capabilities file. An architecture `sorted` does not
/// know goes to a list of its own, for a person to sort; one llama.cpp no
/// longer knows is dropped.
pub fn render(build: &LlamaCpp, extracted: &Extracted, sorted: &Sorting) -> String {
    let known = |names: &[String]| -> Vec<String> {
        extracted
            .architectures
            .iter()
            .filter(|name| names.contains(name))
            .cloned()
            .collect()
    };
    let chat = known(&sorted.chat_architectures);
    let not_chat = known(&sorted.not_chat_architectures);
    let unsorted: Vec<String> = extracted
        .architectures
        .iter()
        .filter(|name| !chat.contains(name) && !not_chat.contains(name))
        .cloned()
        .collect();
    let types: String = extracted
        .tensor_types
        .iter()
        .map(|(name, number)| format!("{name} = {number}\n"))
        .collect();
    format!(
        "{HEADER}\
         build = \"{}\"\n\
         commit = \"{}\"\n\n\
         # LibrIA chats with models of these architectures.\n\
         chat_architectures = {}\n\n\
         # llama.cpp knows these too, but they do not chat: encoders, embedding\n\
         # models, rerankers, decision models, speech, OCR, drafts that help another\n\
         # model write, and text diffusion.\n\
         not_chat_architectures = {}\n\n\
         # New ones, to move by hand into one of the lists above.\n\
         unsorted_architectures = {}\n\n\
         # GGML_TYPE_COUNT, one more than the highest number below. The numbers have\n\
         # holes: a type is known when it is listed, not when it is below the count.\n\
         tensor_type_count = {}\n\n\
         # The types of numbers it reads in weights, with their number in GGUF files.\n\
         [tensor_types]\n{types}",
        build.build,
        build.commit,
        list(&chat),
        list(&not_chat),
        list(&unsorted),
        extracted.tensor_type_count,
    )
}

const HEADER: &str = "\
# What the pinned llama.cpp build can run, read in its sources by
# `just engine-capabilities`, which writes this file again after an update
# (tools/engine/README.md). The compatibility verdict and the GGUF engine
# read it. Only the sorting of the architectures is done by hand.

";

/// A TOML list, one name per line, so that an update compares line by line.
fn list(names: &[String]) -> String {
    if names.is_empty() {
        return "[]".to_owned();
    }
    let lines: String = names
        .iter()
        .map(|name| format!("    {name:?},\n"))
        .collect();
    format!("[\n{lines}]")
}

#[cfg(test)]
mod tests {
    use super::*;

    const LLAMA_ARCH: &str = r#"
static const std::map<llm_arch, const char *> LLM_ARCH_NAMES = {
    { LLM_ARCH_CLIP,    "clip"    }, // dummy, only used by llama-quantize
    { LLM_ARCH_LLAMA,   "llama"   },
    { LLM_ARCH_QWEN2,   "qwen2"   },
    { LLM_ARCH_UNKNOWN, "(unknown)" },
};
static const std::map<llm_kv, const char *> LLM_KV_NAMES = {
    { LLM_KV_GENERAL_TYPE, "general.type" },
};
"#;

    const GGML: &str = "
    enum ggml_type {
        GGML_TYPE_F32     = 0,
        GGML_TYPE_F16     = 1,
        // GGML_TYPE_Q4_2 = 4, support has been removed
        GGML_TYPE_MXFP4   = 39, // MXFP4 (1 block)
        GGML_TYPE_PTQ1_0  = 143, // ternary, group 128
        GGML_TYPE_COUNT   = 144,
    };
    enum ggml_prec {
        GGML_PREC_F32 = 10,
    };
";

    fn build() -> LlamaCpp {
        LlamaCpp {
            release: "v1.2.0".to_owned(),
            build: "b13368".to_owned(),
            commit: "7b923e60af99239b876f33c192b736623ab573cf".to_owned(),
            repository: "https://github.com/ggml-org/llama.cpp".to_owned(),
        }
    }

    fn strings(items: &[&str]) -> Vec<String> {
        items.iter().map(|item| (*item).to_owned()).collect()
    }

    fn table(text: &str) -> toml::Table {
        text.parse().unwrap()
    }

    #[test]
    fn the_architectures_are_those_of_the_table_but_the_unknown_one() {
        let extracted = extract(LLAMA_ARCH, GGML).unwrap();

        assert_eq!(extracted.architectures, ["clip", "llama", "qwen2"]);
    }

    #[test]
    fn the_tensor_types_come_with_their_numbers_without_the_removed_ones() {
        let extracted = extract(LLAMA_ARCH, GGML).unwrap();

        let types: Vec<(&str, u32)> = extracted
            .tensor_types
            .iter()
            .map(|(name, number)| (name.as_str(), *number))
            .collect();
        assert_eq!(
            types,
            [("F32", 0), ("F16", 1), ("MXFP4", 39), ("PTQ1_0", 143)]
        );
        assert_eq!(extracted.tensor_type_count, 144);
    }

    #[test]
    fn sources_laid_out_otherwise_are_refused_rather_than_read_as_empty() {
        let no_table = extract("int main() {}", GGML);
        let no_types = extract(LLAMA_ARCH, "enum ggml_op {};");
        let no_count = extract(
            LLAMA_ARCH,
            &GGML.replace("GGML_TYPE_COUNT", "GGML_TYPE_LAST"),
        );

        assert!(no_table.is_err());
        assert!(no_types.is_err());
        assert!(no_count.is_err());
    }

    #[test]
    fn the_file_keeps_the_sorting_and_sets_the_new_architectures_apart() {
        let extracted = extract(LLAMA_ARCH, GGML).unwrap();
        let sorted = Sorting {
            chat_architectures: strings(&["llama", "gone"]),
            not_chat_architectures: strings(&["clip"]),
        };

        let file = table(&render(&build(), &extracted, &sorted));

        let list = |key: &str| file[key].clone().try_into::<Vec<String>>().unwrap();
        assert_eq!(list("chat_architectures"), ["llama"]);
        assert_eq!(list("not_chat_architectures"), ["clip"]);
        assert_eq!(list("unsorted_architectures"), ["qwen2"]);
    }

    #[test]
    fn the_file_names_the_build_and_its_tensor_types() {
        let extracted = extract(LLAMA_ARCH, GGML).unwrap();

        let file = table(&render(&build(), &extracted, &Sorting::default()));

        assert_eq!(file["build"].as_str(), Some("b13368"));
        assert_eq!(file["commit"].as_str(), Some(build().commit.as_str()));
        assert_eq!(file["tensor_type_count"].as_integer(), Some(144));
        assert_eq!(file["tensor_types"]["MXFP4"].as_integer(), Some(39));
    }

    #[test]
    fn the_sorting_written_is_the_sorting_read_back() {
        let extracted = extract(LLAMA_ARCH, GGML).unwrap();
        let sorted = Sorting {
            chat_architectures: strings(&["llama", "qwen2"]),
            not_chat_architectures: strings(&["clip"]),
        };

        let text = render(&build(), &extracted, &sorted);

        assert_eq!(sorting(&text).unwrap(), sorted);
    }

    #[test]
    fn the_committed_capabilities_are_the_pinned_build_s_all_sorted() {
        let pins =
            crate::pins::Pins::parse(include_str!("../../../engines/llama-server.toml")).unwrap();
        let file = table(include_str!(
            "../../../engines/llama-server-capabilities.toml"
        ));

        assert_eq!(file["build"].as_str(), Some(pins.llama_cpp.build.as_str()));
        assert_eq!(
            file["commit"].as_str(),
            Some(pins.llama_cpp.commit.as_str())
        );
        assert_eq!(
            file["unsorted_architectures"].as_array().map(Vec::len),
            Some(0),
            "sort them into chat_architectures or not_chat_architectures"
        );
    }
}
