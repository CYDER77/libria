use libria_domain::{ModelFile, RepositoryId};

use crate::ApplicationError;
use crate::ports::ModelCatalog;

/// Use case: the user opens a repository of the catalogue to choose a
/// file, often among several quantizations of one model. Gives the files
/// a model can be loaded from, with their size, quantization and
/// checksum.
pub fn list_model_files(
    catalog: &dyn ModelCatalog,
    repository: &RepositoryId,
) -> Result<Vec<ModelFile>, ApplicationError> {
    Ok(catalog.list_files(repository)?)
}

#[cfg(test)]
mod tests {
    use libria_domain::{Quantization, Sha256};

    use super::*;
    use crate::fakes::FakeModelCatalog;
    use crate::ports::CatalogError;

    fn repository() -> RepositoryId {
        RepositoryId::new("Qwen/Qwen2.5-0.5B-Instruct-GGUF").unwrap()
    }

    fn file(name: &str, size_bytes: u64) -> ModelFile {
        ModelFile::new(
            name,
            size_bytes,
            Sha256::from_hex(&"ab".repeat(32)).unwrap(),
        )
        .unwrap()
    }

    #[test]
    fn the_files_of_a_repository_come_with_their_quantization() {
        let catalog = FakeModelCatalog::default().with_files(
            repository(),
            vec![
                file("qwen2.5-0.5b-instruct-q4_k_m.gguf", 491_400_032),
                file("qwen2.5-0.5b-instruct-q8_0.gguf", 675_710_816),
            ],
        );

        let files = list_model_files(&catalog, &repository()).unwrap();

        let labels: Vec<_> = files
            .iter()
            .map(|file| file.quantization().map(Quantization::label))
            .collect();
        assert_eq!(labels, [Some("Q4_K_M"), Some("Q8_0")]);
    }

    #[test]
    fn an_unknown_repository_is_not_found() {
        let catalog = FakeModelCatalog::default();

        assert_eq!(
            list_model_files(&catalog, &repository()),
            Err(ApplicationError::Catalog(CatalogError::RepositoryNotFound))
        );
    }
}
