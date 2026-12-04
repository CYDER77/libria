use std::path::{Path, PathBuf};

use crate::DomainError;

/// The format of a model, which decides how it is loaded, and by which
/// engine.
///
/// The enum is deliberately not `#[non_exhaustive]`: when a variant is
/// added, the compiler must point at every `match` that has to handle it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModelFormat {
    /// A single-file model in the llama.cpp GGUF format.
    Gguf,
    /// A model in Hugging Face's layout, which is a folder, not a file: its
    /// configuration (`config.json`, `generation_config.json`), its
    /// tokenizer (`tokenizer.json`, `tokenizer_config.json`, which holds
    /// the chat template) and its weights in one or more `*.safetensors`
    /// files, listed in `model.safetensors.index.json` when there are
    /// several. The folder's files tell this format, not the first bytes
    /// of one of them.
    Safetensors,
}

/// The four bytes every GGUF file starts with.
const GGUF_SIGNATURE: &[u8] = b"GGUF";

impl ModelFormat {
    /// How many bytes from the start of a file [`Self::from_signature`]
    /// needs to tell its format.
    pub const SIGNATURE_LEN: usize = GGUF_SIGNATURE.len();

    /// The format of a single-file model that starts with `first_bytes`, or
    /// `None` when no supported format starts that way. The format is told
    /// by these bytes, never by the file's extension, which anyone can
    /// change. It is never [`Self::Safetensors`], whose models are folders.
    pub fn from_signature(first_bytes: &[u8]) -> Option<Self> {
        first_bytes
            .starts_with(GGUF_SIGNATURE)
            .then_some(Self::Gguf)
    }

    /// The format of a model that is a folder holding files named `names`,
    /// or `None` when it does not look like a model: it is
    /// [`Self::Safetensors`] when it holds `config.json` and its weights,
    /// `model.safetensors` or `model.safetensors.index.json`. Whether every
    /// file the engine reads is there is checked when the model loads,
    /// which names the one missing.
    pub fn from_folder_files<'a>(names: impl IntoIterator<Item = &'a str>) -> Option<Self> {
        let (mut config, mut weights) = (false, false);
        for name in names {
            config |= name == "config.json";
            weights |= matches!(name, "model.safetensors" | "model.safetensors.index.json");
        }
        (config && weights).then_some(Self::Safetensors)
    }
}

/// A model the user can chat with: how to show it, where to load it from,
/// and in which format, which says whether that place is a file or a
/// folder.
///
/// It only describes the model. Whether its files exist or are readable is
/// checked by the adapter that loads it, because the domain does no I/O.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelDescriptor {
    display_name: String,
    path: PathBuf,
    format: ModelFormat,
}

impl ModelDescriptor {
    /// Describes a model, or returns [`DomainError::EmptyModelName`] when the
    /// display name is blank, or [`DomainError::EmptyModelPath`] when the
    /// path is empty.
    pub fn new(
        display_name: impl Into<String>,
        path: impl Into<PathBuf>,
        format: ModelFormat,
    ) -> Result<Self, DomainError> {
        let display_name = display_name.into();
        if display_name.trim().is_empty() {
            return Err(DomainError::EmptyModelName);
        }
        let path = path.into();
        if path.as_os_str().is_empty() {
            return Err(DomainError::EmptyModelPath);
        }
        Ok(Self {
            display_name,
            path,
            format,
        })
    }

    /// The name shown to the user.
    pub fn display_name(&self) -> &str {
        &self.display_name
    }

    /// Where the model is on disk: the file of a GGUF model, the folder of
    /// a safetensors model.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// The model's file format.
    pub fn format(&self) -> ModelFormat {
        self.format
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn a_descriptor_keeps_its_name_path_and_format() {
        let model =
            ModelDescriptor::new("Mistral 7B", "/models/mistral.gguf", ModelFormat::Gguf).unwrap();

        assert_eq!(model.display_name(), "Mistral 7B");
        assert_eq!(model.path(), Path::new("/models/mistral.gguf"));
        assert_eq!(model.format(), ModelFormat::Gguf);
    }

    #[test]
    fn a_safetensors_model_is_described_by_its_folder() {
        let model = ModelDescriptor::new(
            "Qwen2.5 0.5B",
            "/models/Qwen2.5-0.5B-Instruct",
            ModelFormat::Safetensors,
        )
        .unwrap();

        assert_eq!(model.path(), Path::new("/models/Qwen2.5-0.5B-Instruct"));
        assert_eq!(model.format(), ModelFormat::Safetensors);
    }

    #[test]
    fn a_blank_display_name_is_rejected() {
        assert_eq!(
            ModelDescriptor::new("  ", "/models/mistral.gguf", ModelFormat::Gguf),
            Err(DomainError::EmptyModelName)
        );
    }

    #[test]
    fn an_empty_path_is_rejected() {
        assert_eq!(
            ModelDescriptor::new("Mistral 7B", "", ModelFormat::Gguf),
            Err(DomainError::EmptyModelPath)
        );
    }

    #[test]
    fn a_file_that_starts_with_the_gguf_signature_is_gguf() {
        assert_eq!(
            ModelFormat::from_signature(b"GGUF\x03\x00\x00\x00"),
            Some(ModelFormat::Gguf)
        );
        assert_eq!(
            ModelFormat::from_signature(b"GGUF"),
            Some(ModelFormat::Gguf)
        );
    }

    #[test]
    fn a_file_that_starts_otherwise_or_too_short_has_no_known_format() {
        for first_bytes in [&b"PK\x03\x04"[..], b"gguf", b"GGU", b""] {
            assert_eq!(
                ModelFormat::from_signature(first_bytes),
                None,
                "{first_bytes:?}"
            );
        }
    }

    #[test]
    fn a_folder_with_a_configuration_and_safetensors_weights_is_safetensors() {
        let single = ["config.json", "model.safetensors", "tokenizer.json"];
        let split = [
            "config.json",
            "model.safetensors.index.json",
            "model-00001-of-00002.safetensors",
        ];

        assert_eq!(
            ModelFormat::from_folder_files(single),
            Some(ModelFormat::Safetensors)
        );
        assert_eq!(
            ModelFormat::from_folder_files(split),
            Some(ModelFormat::Safetensors)
        );
    }

    #[test]
    fn a_folder_without_its_configuration_or_its_weights_has_no_known_format() {
        let folders: [&[&str]; 4] = [
            &["model.safetensors", "tokenizer.json"],
            &["config.json", "pytorch_model.bin"],
            &["config.json", "consolidated.safetensors"],
            &[],
        ];

        for names in folders {
            assert_eq!(
                ModelFormat::from_folder_files(names.iter().copied()),
                None,
                "{names:?}"
            );
        }
    }

    #[test]
    fn the_first_signature_len_bytes_of_a_file_are_enough_to_tell_its_format() {
        let start_of_file = b"GGUF\x03\x00\x00\x00\x2a\x00";

        assert_eq!(
            ModelFormat::from_signature(&start_of_file[..ModelFormat::SIGNATURE_LEN]),
            Some(ModelFormat::Gguf)
        );
    }
}
