use crate::{Checksum, DomainError, Quantization, RepositoryId};

/// One file of a catalogue repository: its name, its size, its
/// quantization when the name says it, and the checksum its content must
/// have. A model is one such file, or several (see
/// [`ModelPackage`](crate::ModelPackage)).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelFile {
    name: String,
    size_bytes: u64,
    quantization: Option<Quantization>,
    checksum: Checksum,
}

impl ModelFile {
    /// Describes a file, or returns [`DomainError::EmptyFileName`] when the
    /// name is blank. The name is the file's path inside its repository,
    /// folders included. The quantization is read from it (see
    /// [`Quantization::from_file_name`]). The checksum is a SHA-256 or a
    /// Git blob id, whichever the catalogue gives.
    pub fn new(
        name: &str,
        size_bytes: u64,
        checksum: impl Into<Checksum>,
    ) -> Result<Self, DomainError> {
        if name.trim().is_empty() {
            return Err(DomainError::EmptyFileName);
        }
        Ok(Self {
            name: name.to_owned(),
            size_bytes,
            quantization: Quantization::from_file_name(name),
            checksum: checksum.into(),
        })
    }

    /// The file's path inside its repository.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The file's size, in bytes.
    pub fn size_bytes(&self) -> u64 {
        self.size_bytes
    }

    /// The quantization its name says, if it says one.
    pub fn quantization(&self) -> Option<&Quantization> {
        self.quantization.as_ref()
    }

    /// The checksum the file's content must have.
    pub fn checksum(&self) -> &Checksum {
        &self.checksum
    }

    /// The name of the split model the file is a part of: its path
    /// without "-00001-of-00003.gguf", the same for every part. `None`
    /// for a file that is no part (see [`Self::is_split_part`]).
    pub fn split_model_name(&self) -> Option<&str> {
        if !self.is_split_part() {
            return None;
        }
        // "-00001-of-00003.gguf": the part number, "of", the count and the
        // extension, the last three separated by dashes.
        self.name.rsplitn(4, '-').nth(3)
    }

    /// Whether the file is one part of a model split into several files,
    /// as llama.cpp's `gguf-split` names them: "…-00001-of-00003.gguf".
    /// Such a part cannot be loaded without the others.
    pub fn is_split_part(&self) -> bool {
        let file_name = self.name.rsplit('/').next().unwrap_or_default();
        let lower = file_name.to_ascii_lowercase();
        let Some(stem) = lower.strip_suffix(".gguf") else {
            return false;
        };
        // From the end: the part count, "of", the part number.
        let mut pieces = stem.rsplit('-');
        let count = pieces.next();
        let of = pieces.next();
        let number = pieces.next();
        matches!((number, of, count), (Some(number), Some("of"), Some(count))
            if is_part_number(number) && is_part_number(count))
    }

    /// Whether the file is, by its name, a multi-token prediction (MTP)
    /// head: the extra layers that let a model write several tokens per
    /// step, which hold none of the model itself and cannot chat alone.
    ///
    /// Only the name can tell before the file is downloaded, so this
    /// follows how Unsloth names them, "MTP/mtp-….gguf": a folder named
    /// "mtp", or a file name starting with "mtp-", in any case. A head
    /// named otherwise is still refused when it loads, as an incomplete
    /// model.
    pub fn is_multi_token_prediction_head(&self) -> bool {
        let lower = self.name.to_ascii_lowercase();
        let mut components = lower.rsplit('/');
        let file_name = components.next().unwrap_or_default();
        file_name.starts_with("mtp-") || components.any(|folder| folder == "mtp")
    }

    /// Whether the file is, by its name, a companion of a model rather
    /// than a model: it goes with one and cannot chat alone. Six kinds
    /// are known, named as their publishers name them, a "word" being a
    /// run of letters and digits of the file name:
    /// - a vision projector, the image encoder of a model that sees
    ///   images: a file name starting with "mmproj", as llama.cpp's tools
    ///   write it, or with "mmproj" for a word;
    /// - a multi-token prediction head (see
    ///   [`Self::is_multi_token_prediction_head`]);
    /// - a DFlash draft, which guesses the next tokens for its model and
    ///   needs it: a word "dflash", a version number may follow;
    /// - a DSpark or EAGLE-3 draft, which does the same: a word "dspark",
    ///   or a file name starting with "eagle3-" (Eagle is also a family of
    ///   whole models);
    /// - an importance matrix, the statistics a quantization was made
    ///   with: a file name starting with "imatrix", or a name ending with
    ///   it before the extension;
    /// - a LoRA adapter, which loads over a model: a word "lora", and no
    ///   word "merged", which names a model the adapter was merged into.
    pub fn is_companion(&self) -> bool {
        let lower = self.name.to_ascii_lowercase();
        let file_name = lower.rsplit('/').next().unwrap_or_default();
        let stem = file_name.strip_suffix(".gguf").unwrap_or(file_name);
        let words: Vec<&str> = stem
            .split(|character: char| !character.is_ascii_alphanumeric())
            .collect();
        let has_word = |word: &str| words.contains(&word);
        let is_dflash = |word: &&str| {
            word.strip_prefix("dflash")
                .is_some_and(|version| version.bytes().all(|byte| byte.is_ascii_digit()))
        };
        file_name.starts_with("mmproj")
            || has_word("mmproj")
            || self.is_multi_token_prediction_head()
            || words.iter().any(is_dflash)
            || has_word("dspark")
            || file_name.starts_with("eagle3-")
            || stem.starts_with("imatrix")
            || stem.ends_with("imatrix")
            || (has_word("lora") && !has_word("merged"))
    }
}

/// Whether `text` is a part number as `gguf-split` writes it: five digits.
fn is_part_number(text: &str) -> bool {
    text.len() == 5 && text.bytes().all(|byte| byte.is_ascii_digit())
}

/// A file of the catalogue and the repository it belongs to: what to
/// download, and from where.
///
/// The fields are public because it is plain data: each one checks its
/// own rules.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteFile {
    /// The repository the file belongs to.
    pub repository: RepositoryId,
    /// The file.
    pub file: ModelFile,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{GitBlobSha1, Sha256};

    fn some_sha256() -> Sha256 {
        Sha256::from_hex(&"ab".repeat(32)).unwrap()
    }

    #[test]
    fn a_model_file_keeps_its_name_size_and_checksum() {
        let file = ModelFile::new(
            "qwen2.5-0.5b-instruct-q4_k_m.gguf",
            491_400_032,
            some_sha256(),
        )
        .unwrap();

        assert_eq!(file.name(), "qwen2.5-0.5b-instruct-q4_k_m.gguf");
        assert_eq!(file.size_bytes(), 491_400_032);
        assert_eq!(file.checksum(), &Checksum::Sha256(some_sha256()));
    }

    #[test]
    fn a_small_file_kept_in_git_is_checked_by_its_git_blob_id() {
        let blob = GitBlobSha1::from_hex(&"0d".repeat(20)).unwrap();

        let file = ModelFile::new("config.json", 659, blob.clone()).unwrap();

        assert_eq!(file.checksum(), &Checksum::GitBlobSha1(blob));
    }

    #[test]
    fn a_model_file_s_quantization_is_read_from_its_name() {
        let file = ModelFile::new("qwen2.5-0.5b-instruct-q4_k_m.gguf", 1, some_sha256()).unwrap();

        assert_eq!(file.quantization().map(Quantization::label), Some("Q4_K_M"));
    }

    #[test]
    fn a_model_file_whose_name_names_no_quantization_has_none() {
        let file = ModelFile::new("model.gguf", 1, some_sha256()).unwrap();

        assert_eq!(file.quantization(), None);
    }

    #[test]
    fn a_part_of_a_split_model_is_told_apart_by_its_name() {
        let parts = [
            "Llama-3.3-70B-Instruct-Q4_K_M-00001-of-00002.gguf",
            "Q5_K_M/Qwen3-235B-A22B-00003-of-00004.gguf",
            "model-00002-OF-00002.GGUF",
        ];
        let whole = [
            "qwen2.5-0.5b-instruct-q4_k_m.gguf",
            // A folder named like a part says nothing of the file in it.
            "model-00001-of-00002/model-q4_0.gguf",
            "model-of-00002.gguf",
            "model-00001-of-.gguf",
            "model-1-of-2-q4_0.gguf",
        ];

        for name in parts {
            let file = ModelFile::new(name, 1, some_sha256()).unwrap();
            assert!(file.is_split_part(), "{name}");
        }
        for name in whole {
            let file = ModelFile::new(name, 1, some_sha256()).unwrap();
            assert!(!file.is_split_part(), "{name}");
        }
    }

    #[test]
    fn a_multi_token_prediction_head_is_told_apart_by_its_name() {
        let heads = [
            "MTP/mtp-Qwen3.8-Flash-Next-Q4_K_M.gguf",
            "MTP/mtp-Qwen3.8-Flash-Next-shared-Q8_0.gguf",
            "mtp-Qwen3.8-Flash-Next-BF16.gguf",
            "mtp/Qwen3.8-Flash-Next-head.gguf",
            "MTP-Q4_K_M.GGUF",
        ];
        let models = [
            "qwen2.5-0.5b-instruct-q4_k_m.gguf",
            "Q4_K_M/Qwen3.8-Flash-Next-Q4_K_M.gguf",
            // "mtp" inside a name, or at the start of a longer word, says
            // nothing of the file.
            "Qwen3-mtp-Q4_K_M.gguf",
            "mtpx-model-q4_0.gguf",
            "mtp-models/model-q4_0.gguf",
        ];

        for name in heads {
            let file = ModelFile::new(name, 1, some_sha256()).unwrap();
            assert!(file.is_multi_token_prediction_head(), "{name}");
        }
        for name in models {
            let file = ModelFile::new(name, 1, some_sha256()).unwrap();
            assert!(!file.is_multi_token_prediction_head(), "{name}");
        }
    }

    #[test]
    fn a_vision_projector_is_told_apart_by_its_name() {
        let projectors = [
            "mmproj-F16.gguf",
            "mmproj-Qwen3.8-Flash-Next-BF16.gguf",
            "MMPROJ-model-f32.GGUF",
            "vision/mmproj-BF16.gguf",
            // Named after its model.
            "Ternary-Bonsai-2-9B-mmproj-Q8_0.gguf",
        ];
        let models = [
            "qwen2.5-0.5b-instruct-q4_k_m.gguf",
            // Letters inside a word, or a folder, say nothing of the file.
            "Qwen-mmprojector-free-Q4_K_M.gguf",
            "mmproj/model-q4_0.gguf",
        ];

        for name in projectors {
            let file = ModelFile::new(name, 1, some_sha256()).unwrap();
            assert!(file.is_companion(), "{name}");
        }
        for name in models {
            let file = ModelFile::new(name, 1, some_sha256()).unwrap();
            assert!(!file.is_companion(), "{name}");
        }
    }

    #[test]
    fn an_importance_matrix_is_told_apart_by_its_name() {
        let matrices = [
            "imatrix_unsloth.gguf",
            "imatrix.gguf",
            "Qwen3-8B.imatrix.gguf",
            "Llama-3.2-3B-Instruct-imatrix.GGUF",
        ];
        let models = [
            "Llama-3.2-3B-Instruct.i1-Q4_K_M.gguf",
            // A model named after the imatrix it was quantized with.
            "Llama-3.2-3B-Instruct-imatrix-Q4_K_M.gguf",
        ];

        for name in matrices {
            let file = ModelFile::new(name, 1, some_sha256()).unwrap();
            assert!(file.is_companion(), "{name}");
        }
        for name in models {
            let file = ModelFile::new(name, 1, some_sha256()).unwrap();
            assert!(!file.is_companion(), "{name}");
        }
    }

    #[test]
    fn a_lora_adapter_is_told_apart_by_its_name() {
        let adapters = [
            "Qwen4-35B-A3B-Uncensored-LoRA.gguf",
            "recompute/Qwen4-35B-A3B-Uncensored-Repair-LoRA.gguf",
            "lora_writer-f16.gguf",
            "Llama-3.2-3B.lora.Q8_0.gguf",
        ];
        let models = [
            // Words that only hold the letters.
            "Flora-7B-Q4_K_M.gguf",
            "Explora-3B-Q8_0.gguf",
            // A model a LoRA was merged into.
            "Llama-3-8B-LoRA-merged-Q4_K_M.gguf",
        ];

        for name in adapters {
            let file = ModelFile::new(name, 1, some_sha256()).unwrap();
            assert!(file.is_companion(), "{name}");
        }
        for name in models {
            let file = ModelFile::new(name, 1, some_sha256()).unwrap();
            assert!(!file.is_companion(), "{name}");
        }
    }

    #[test]
    fn the_parts_of_a_split_model_share_its_name() {
        let first =
            ModelFile::new("Q8_0/Model-Q8_0-00001-of-00002.gguf", 1, some_sha256()).unwrap();
        let second =
            ModelFile::new("Q8_0/Model-Q8_0-00002-of-00002.gguf", 1, some_sha256()).unwrap();
        let other =
            ModelFile::new("BF16/Model-BF16-00001-of-00002.gguf", 1, some_sha256()).unwrap();
        let whole = ModelFile::new("Model-Q8_0.gguf", 1, some_sha256()).unwrap();

        assert_eq!(first.split_model_name(), Some("Q8_0/Model-Q8_0"));
        assert_eq!(second.split_model_name(), first.split_model_name());
        assert_eq!(other.split_model_name(), Some("BF16/Model-BF16"));
        assert_eq!(whole.split_model_name(), None);
    }

    #[test]
    fn a_dflash_draft_is_told_apart_by_its_name() {
        let drafts = [
            "MTP/dflash-Qwen4-35B-A3B-Q4_K_M.gguf",
            "Ternary-Bonsai-2-9B-DFlash2-Q8_0.gguf",
            "dflash.gguf",
        ];
        let models = [
            "Qwen4-35B-A3B-Dflashy-Q4_K_M.gguf",
            "DFlash/model-Q8_0.gguf",
        ];

        for name in drafts {
            let file = ModelFile::new(name, 1, some_sha256()).unwrap();
            assert!(file.is_companion(), "{name}");
        }
        for name in models {
            let file = ModelFile::new(name, 1, some_sha256()).unwrap();
            assert!(!file.is_companion(), "{name}");
        }
    }

    #[test]
    fn a_draft_that_guesses_for_its_model_is_told_apart_by_its_name() {
        let drafts = [
            "dspark-Inkling-2-Mini-Q8_0.gguf",
            "dspark/dspark-Inkling-2-Mini-BF16.gguf",
            "DeepSeek-V4-Flash-DSpark-support.gguf",
            "eagle3-gpt-oss-20b-Q8_0.gguf",
        ];
        let models = [
            "Sparkle-7B-Q4_K_M.gguf",
            "dspark/Inkling-2-Mini-Q8_0.gguf",
            // Eagle is also a family of models that see images.
            "nvidia-Eagle3-8B-Q4_K_M.gguf",
            "eagle3x-7B-Q4_K_M.gguf",
        ];

        for name in drafts {
            let file = ModelFile::new(name, 1, some_sha256()).unwrap();
            assert!(file.is_companion(), "{name}");
        }
        for name in models {
            let file = ModelFile::new(name, 1, some_sha256()).unwrap();
            assert!(!file.is_companion(), "{name}");
        }
    }

    #[test]
    fn a_multi_token_prediction_head_is_a_companion_too() {
        let file = ModelFile::new("MTP/mtp-Qwen3.8-27B-Q4_0.gguf", 1, some_sha256()).unwrap();

        assert!(file.is_companion());
    }

    #[test]
    fn a_blank_file_name_is_rejected() {
        for name in ["", "  "] {
            assert_eq!(
                ModelFile::new(name, 1, some_sha256()),
                Err(DomainError::EmptyFileName)
            );
        }
    }
}
