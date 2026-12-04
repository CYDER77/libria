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
    fn a_blank_file_name_is_rejected() {
        for name in ["", "  "] {
            assert_eq!(
                ModelFile::new(name, 1, some_sha256()),
                Err(DomainError::EmptyFileName)
            );
        }
    }
}
