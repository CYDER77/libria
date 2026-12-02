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
    fn a_blank_file_name_is_rejected() {
        for name in ["", "  "] {
            assert_eq!(
                ModelFile::new(name, 1, some_sha256()),
                Err(DomainError::EmptyFileName)
            );
        }
    }
}
