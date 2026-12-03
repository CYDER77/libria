use crate::{DomainError, Quantization, RepositoryId, Sha256};

/// One file of a catalogue repository that a model can be loaded from:
/// its name, its size, its quantization when the name says it, and the
/// SHA-256 its content must have.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelFile {
    name: String,
    size_bytes: u64,
    quantization: Option<Quantization>,
    sha256: Sha256,
}

impl ModelFile {
    /// Describes a file, or returns [`DomainError::EmptyFileName`] when the
    /// name is blank. The name is the file's path inside its repository,
    /// folders included. The quantization is read from it (see
    /// [`Quantization::from_file_name`]).
    pub fn new(name: &str, size_bytes: u64, sha256: Sha256) -> Result<Self, DomainError> {
        if name.trim().is_empty() {
            return Err(DomainError::EmptyFileName);
        }
        Ok(Self {
            name: name.to_owned(),
            size_bytes,
            quantization: Quantization::from_file_name(name),
            sha256,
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

    /// The SHA-256 the file's content must have.
    pub fn sha256(&self) -> &Sha256 {
        &self.sha256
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
        assert_eq!(file.sha256(), &some_sha256());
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
    fn a_blank_file_name_is_rejected() {
        for name in ["", "  "] {
            assert_eq!(
                ModelFile::new(name, 1, some_sha256()),
                Err(DomainError::EmptyFileName)
            );
        }
    }
}
