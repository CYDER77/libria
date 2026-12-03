use crate::DomainError;

/// Identifies a repository of the model catalogue, as "owner/name"
/// ("Qwen/Qwen2.5-7B-Instruct-GGUF"): the person or organisation that
/// publishes it, then the repository's name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepositoryId(String);

impl RepositoryId {
    /// The repository `id`, or [`DomainError::InvalidRepositoryId`] when
    /// it is not an owner and a name, both non-empty and without spaces,
    /// joined by one slash.
    pub fn new(id: &str) -> Result<Self, DomainError> {
        let well_formed = match id.split_once('/') {
            Some((owner, name)) => is_id_part(owner) && is_id_part(name),
            None => false,
        };
        if !well_formed {
            return Err(DomainError::InvalidRepositoryId);
        }
        Ok(Self(id.to_owned()))
    }

    /// The id as written, "owner/name".
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Who publishes the repository: the part before the slash.
    pub fn owner(&self) -> &str {
        // `new` made sure there is a slash; the fallback is never used.
        self.0.split_once('/').map_or("", |(owner, _)| owner)
    }

    /// The repository's own name: the part after the slash.
    pub fn name(&self) -> &str {
        // `new` made sure there is a slash; the fallback is never used.
        self.0.split_once('/').map_or("", |(_, name)| name)
    }
}

/// Whether `part` can be the owner or the name of a repository id: not
/// empty, with no slash nor whitespace.
fn is_id_part(part: &str) -> bool {
    !part.is_empty() && !part.contains(|c: char| c == '/' || c.is_whitespace())
}

/// A repository of the model catalogue, as a search lists it.
///
/// The fields are public because it is plain data: the repository id
/// checks its own form, and no rule links the fields.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteModel {
    /// Which repository this is.
    pub repository: RepositoryId,
    /// The licence the publisher declared, as the catalogue names it
    /// ("apache-2.0", "llama3.1", "other"...), or `None` when there is
    /// none. Not always an SPDX identifier.
    pub licence: Option<String>,
    /// How many times its files were downloaded, as the catalogue counts.
    pub downloads: u64,
    /// Whether the publisher asks users to accept terms, or to be
    /// approved, before they may download its files.
    pub gated: bool,
}

impl RemoteModel {
    /// Who publishes the model, taken from its repository id.
    pub fn author(&self) -> &str {
        self.repository.owner()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_repository_id_keeps_its_text_and_gives_its_owner_and_name() {
        let id = RepositoryId::new("Qwen/Qwen2.5-7B-Instruct-GGUF").unwrap();

        assert_eq!(id.as_str(), "Qwen/Qwen2.5-7B-Instruct-GGUF");
        assert_eq!(id.owner(), "Qwen");
        assert_eq!(id.name(), "Qwen2.5-7B-Instruct-GGUF");
    }

    #[test]
    fn a_repository_id_not_made_of_an_owner_and_a_name_is_rejected() {
        let wrong = [
            "",
            "gpt2",
            "/name",
            "owner/",
            "owner/name/extra",
            "owner /name",
            "owner/my model",
        ];

        for id in wrong {
            assert_eq!(
                RepositoryId::new(id),
                Err(DomainError::InvalidRepositoryId),
                "{id:?}"
            );
        }
    }

    #[test]
    fn a_remote_model_s_author_is_the_owner_of_its_repository() {
        let model = RemoteModel {
            repository: RepositoryId::new("bartowski/Llama-3.2-3B-Instruct-GGUF").unwrap(),
            licence: Some("llama3.2".to_owned()),
            downloads: 120_000,
            gated: false,
        };

        assert_eq!(model.author(), "bartowski");
    }
}
