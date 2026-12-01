use std::path::{Path, PathBuf};

use crate::DomainError;

/// The file format of a model, which decides how it is loaded.
///
/// Only GGUF is supported for now; Safetensors will be added as a variant.
/// The enum is deliberately not `#[non_exhaustive]`: when a variant is
/// added, the compiler must point at every `match` that has to handle it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModelFormat {
    /// A single-file model in the llama.cpp GGUF format.
    Gguf,
}

/// A model the user can chat with: how to show it and where to load it from.
///
/// It only describes the model. Whether the file exists or is readable is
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

    /// Where the model file is on disk.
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
}
