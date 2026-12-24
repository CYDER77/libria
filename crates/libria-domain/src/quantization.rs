use crate::Quality;

/// How a GGUF file's weights were compressed, as its file name says:
/// "Q4_K_M", "IQ3_XXS", "Q8_0", "F16"... Fewer bits per weight make a
/// smaller file and a less precise model.
///
/// It is read from the file name, which follows a naming habit of the
/// people who publish models, not a rule: the types inside the file can
/// differ. It is meant to help the user choose a file, nothing more.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Quantization(String);

/// The float types, as written in file names, and the label each gets.
const FLOAT_TYPES: [(&str, &str); 6] = [
    ("F16", "F16"),
    ("FP16", "F16"),
    ("BF16", "BF16"),
    ("F32", "F32"),
    ("FP32", "F32"),
    ("MXFP4", "MXFP4"),
];

/// What starts a llama.cpp quantized type: "Q" for the classic and
/// k-quants, "IQ" for the importance-matrix ones, "TQ" for the ternary
/// ones. "IQ" and "TQ" come first, as "Q" alone would cut them short.
const QUANT_PREFIXES: [&str; 3] = ["IQ", "TQ", "Q"];

/// The parts that may follow the bits per weight, after underscores, in
/// llama.cpp's quantized types: "Q4_K_M" is "K" then "M", "Q4_0_4_4" is
/// "0", "4", "4".
const QUANT_PARTS: [&str; 12] = [
    "0", "1", "4", "8", "K", "XXS", "XS", "S", "M", "L", "XL", "NL",
];

impl Quantization {
    /// The quantization named in `file_name`, upper-cased, or `None` when
    /// the name carries none that is recognised. The name may include the
    /// folders of its repository, the extension and the part number of a
    /// split file ("-00001-of-00003"). When several pieces of the name
    /// look like a quantization, the last one is taken: by habit it comes
    /// last, after the model's name.
    pub fn from_file_name(file_name: &str) -> Option<Self> {
        file_name
            .split(['/', '-', '.'])
            .filter_map(label_of)
            .next_back()
            .map(Self)
    }

    /// The quantization as written in file names, upper-cased.
    pub fn label(&self) -> &str {
        &self.0
    }

    /// The level its label stands for, by the bits it names: a guess, as a
    /// file mixes types, some finer than the label (Unsloth's "UD-" files
    /// most of all), until its header is read
    /// ([`WeightsSize::quality`](crate::WeightsSize::quality)).
    pub fn quality(&self) -> Quality {
        let bits = QUANT_PREFIXES
            .iter()
            .find_map(|prefix| self.0.strip_prefix(prefix))
            .and_then(|rest| rest.chars().next());
        match (bits, self.0.as_str()) {
            (Some('1'), _) => Quality::VeryCoarse,
            (Some('2'), _) => Quality::Coarse,
            // Without a prefix, but of 4 bits.
            (Some('3' | '4'), _) | (None, "MXFP4") => Quality::Balanced,
            (Some(_), _) => Quality::Fine,
            (None, _) => Quality::Unquantized,
        }
    }

    /// Whether an engine that reads `tensor_types` knows the weights the
    /// label names. "Q4_K_M" and "Q4_K_S" both mix "Q4_K" with other types,
    /// so the size at the end is not compared, on either side.
    pub fn is_known_to(&self, tensor_types: &[String]) -> bool {
        tensor_types
            .iter()
            .any(|tensor_type| without_size(tensor_type) == without_size(&self.0))
    }
}

/// The sizes that may end a label: how much of a model is kept in finer
/// types than the one named.
const SIZES: [&str; 6] = ["XXS", "XS", "S", "M", "L", "XL"];

/// `label` without the size that ends it, if one does.
fn without_size(label: &str) -> &str {
    match label.rsplit_once('_') {
        Some((family, size)) if SIZES.contains(&size) => family,
        _ => label,
    }
}

/// The label of `piece`, one piece of a file name between separators,
/// when it names a quantization.
fn label_of(piece: &str) -> Option<String> {
    let piece = piece.to_ascii_uppercase();
    if let Some((_, label)) = FLOAT_TYPES.iter().find(|(name, _)| *name == piece) {
        return Some((*label).to_owned());
    }
    is_quantized_type(&piece).then_some(piece)
}

/// Whether `piece` (upper-cased) names a quantized type: a prefix, the
/// bits per weight (1 to 8, but llama.cpp has no 7), then at least one
/// known part.
fn is_quantized_type(piece: &str) -> bool {
    let Some(rest) = QUANT_PREFIXES
        .iter()
        .find_map(|prefix| piece.strip_prefix(prefix))
    else {
        return false;
    };
    let mut parts = rest.split('_');
    let bits_ok = matches!(parts.next(), Some("1" | "2" | "3" | "4" | "5" | "6" | "8"));
    let variant: Vec<&str> = parts.collect();
    bits_ok && !variant.is_empty() && variant.iter().all(|part| QUANT_PARTS.contains(part))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn label(file_name: &str) -> Option<String> {
        Quantization::from_file_name(file_name).map(|quantization| quantization.label().to_owned())
    }

    #[test]
    fn the_quantization_is_read_from_real_world_file_names() {
        let cases = [
            ("Meta-Llama-3.1-8B-Instruct-Q4_K_M.gguf", "Q4_K_M"),
            ("qwen2.5-0.5b-instruct-q4_k_m.gguf", "Q4_K_M"),
            ("mistral-7b-instruct-v0.2.Q5_K_S.gguf", "Q5_K_S"),
            ("tinyllama-1.1b-chat-v1.0.Q2_K.gguf", "Q2_K"),
            ("gemma-2-9b-it-Q8_0.gguf", "Q8_0"),
            ("ggml-model-q4_0.gguf", "Q4_0"),
            ("Llama-3.2-3B-Instruct-IQ4_XS.gguf", "IQ4_XS"),
            ("Qwen2.5-7B-Instruct-IQ3_XXS.gguf", "IQ3_XXS"),
            ("Mistral-Nemo-Instruct-2407-IQ4_NL.gguf", "IQ4_NL"),
            ("DeepSeek-R1-Distill-Qwen-7B-Q6_K_L.gguf", "Q6_K_L"),
            ("Qwen3-30B-A3B-UD-Q4_K_XL.gguf", "Q4_K_XL"),
            ("Phi-3.5-mini-instruct-Q4_0_4_4.gguf", "Q4_0_4_4"),
            ("Llama3-8B-1.58-100B-tokens-TQ1_0.gguf", "TQ1_0"),
            ("Qwen3-8B-BF16.gguf", "BF16"),
            ("gemma-2b-it-f32.gguf", "F32"),
            ("gpt-oss-20b-MXFP4.gguf", "MXFP4"),
        ];

        for (file_name, expected) in cases {
            assert_eq!(label(file_name).as_deref(), Some(expected), "{file_name}");
        }
    }

    #[test]
    fn fp16_and_fp32_are_named_f16_and_f32() {
        assert_eq!(
            label("Phi-3-mini-4k-instruct-fp16.gguf").as_deref(),
            Some("F16")
        );
        assert_eq!(label("model-FP32.gguf").as_deref(), Some("F32"));
    }

    #[test]
    fn the_part_number_of_a_split_file_is_not_taken_for_the_quantization() {
        assert_eq!(
            label("Llama-3.3-70B-Instruct-Q4_K_M-00001-of-00002.gguf").as_deref(),
            Some("Q4_K_M")
        );
    }

    #[test]
    fn a_file_in_a_folder_is_read_from_its_whole_path() {
        assert_eq!(
            label("Q5_K_M/Qwen3-235B-A22B-00001-of-00004.gguf").as_deref(),
            Some("Q5_K_M")
        );
    }

    #[test]
    fn when_several_parts_look_like_a_quantization_the_last_one_wins() {
        // Quantized to Q4_K_M from an F16 conversion.
        assert_eq!(label("model-f16-Q4_K_M.gguf").as_deref(), Some("Q4_K_M"));
    }

    #[test]
    fn the_bits_in_the_label_give_the_level() {
        let cases = [
            ("model-IQ1_S.gguf", Quality::VeryCoarse),
            ("model-TQ1_0.gguf", Quality::VeryCoarse),
            ("model-Q1_0.gguf", Quality::VeryCoarse),
            ("model-IQ2_XXS.gguf", Quality::Coarse),
            ("Qwen3.8-27B-UD-Q2_K_XL.gguf", Quality::Coarse),
            ("model-TQ2_0.gguf", Quality::Coarse),
            ("model-IQ3_XXS.gguf", Quality::Balanced),
            ("model-Q3_K_M.gguf", Quality::Balanced),
            ("model-Q4_K_M.gguf", Quality::Balanced),
            ("model-MXFP4.gguf", Quality::Balanced),
            ("model-Q5_K_S.gguf", Quality::Fine),
            ("model-Q6_K_L.gguf", Quality::Fine),
            ("model-Q8_0.gguf", Quality::Fine),
            ("model-F16.gguf", Quality::Unquantized),
            ("model-fp16.gguf", Quality::Unquantized),
            ("model-BF16.gguf", Quality::Unquantized),
            ("model-F32.gguf", Quality::Unquantized),
        ];

        for (name, expected) in cases {
            let quality = Quantization::from_file_name(name).map(|label| label.quality());
            assert_eq!(quality, Some(expected), "{name}");
        }
    }

    #[test]
    fn a_name_without_a_quantization_gives_none() {
        let names = [
            "model.gguf",
            "llama-2-7b.gguf",
            "Qwen2.5-7B-Instruct.gguf",
            "QwQ-32B-Preview.gguf",
            // "Q4" alone names no llama.cpp type: no label beats a wrong one.
            "model-q4.gguf",
            // "Q4_K_Z" has a part no llama.cpp type has.
            "model-Q4_K_Z.gguf",
            "",
        ];

        for file_name in names {
            assert_eq!(label(file_name), None, "{file_name}");
        }
    }

    #[test]
    fn a_label_is_known_when_an_engine_reads_its_type_whatever_the_size() {
        let engine = ["Q4_K", "Q8_0", "IQ2_S", "IQ3_XXS", "TQ1_0", "BF16"].map(str::to_owned);
        let known = |name: &str| {
            Quantization::from_file_name(name).is_some_and(|label| label.is_known_to(&engine))
        };

        // The size after the type tells how a model mixes types, all of the
        // same family.
        for name in [
            "m-Q4_K_M.gguf",
            "m-Q4_K_XL.gguf",
            "m-IQ2_M.gguf",
            "m-IQ3_M.gguf",
        ] {
            assert!(known(name), "{name}");
        }
        for name in ["m-Q8_0.gguf", "m-TQ1_0.gguf", "m-bf16.gguf"] {
            assert!(known(name), "{name}");
        }
        // Repacked for one processor, or of another program: other types.
        for name in ["m-Q4_0_4_4.gguf", "m-TQ3_0.gguf", "m-Q5_K_M.gguf"] {
            assert!(!known(name), "{name}");
        }
    }
}
