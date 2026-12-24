use libria_domain::{Candidate, ModelFormat, RemotePackage, Verdict};

use super::judge_repository::FileJudge;
use crate::ApplicationError;
use crate::ports::ModelCatalog;

/// Use case: the user chose `package`, which what the catalogue says was
/// not enough to judge. Reads its header from the catalogue, a few
/// megabytes, and gives the verdict it leads to; `None` when there is
/// nothing more to learn before downloading: the header is too long to
/// read, or the model is a safetensors one, which has none.
pub fn check_remote_file(
    catalog: &dyn ModelCatalog,
    judge: &FileJudge<'_>,
    package: &RemotePackage,
) -> Result<Option<Verdict>, ApplicationError> {
    if package.package.format() != ModelFormat::Gguf {
        return Ok(None);
    }
    let Some(file) = package.files().next() else {
        return Ok(None);
    };
    let candidate = Candidate::of_package(&package.package);
    let header = catalog.read_header(&file)?;
    Ok(header.map(|header| judge.verdict(&candidate, &header, file.file.size_bytes())))
}

#[cfg(test)]
mod tests {
    use libria_domain::{
        FileHeader, HeaderFacts, ModelFile, ModelPackage, Reason, RepositoryId, Sha256,
    };

    use super::*;
    use crate::fakes::{
        FakeEngineDescription, FakeModelCatalog, FakeSystemMemory, gguf_abilities, gguf_chat_header,
    };
    use crate::ports::CatalogError;

    /// The package of a repository's file `name`, or of its files.
    fn package(format: ModelFormat, names: &[&str]) -> RemotePackage {
        let files = names
            .iter()
            .map(|name| {
                let sha256 = Sha256::from_hex(&"ab".repeat(32)).unwrap();
                ModelFile::new(name, 4_000, sha256).unwrap()
            })
            .collect();
        RemotePackage {
            repository: RepositoryId::new("prism-ml/Ternary-Bonsai-2-9B-gguf").unwrap(),
            package: ModelPackage::new(format, files).unwrap(),
        }
    }

    fn gguf() -> RemotePackage {
        package(ModelFormat::Gguf, &["Ternary-Bonsai-2-9B-PQ2_0.gguf"])
    }

    fn check(
        catalog: &FakeModelCatalog,
        package: &RemotePackage,
    ) -> Result<Option<Verdict>, ApplicationError> {
        let judge = FileJudge {
            engine: &FakeEngineDescription::new(gguf_abilities()),
            memory: &FakeSystemMemory::with_available(16 * 1024 * 1024 * 1024),
        };
        check_remote_file(catalog, &judge, package)
    }

    /// A catalogue where the header of [`gguf`]'s file reads as `header`.
    fn with_header(header: Option<FileHeader>) -> FakeModelCatalog {
        let file = gguf().files().next().unwrap();
        FakeModelCatalog::default().with_header(&file, header)
    }

    #[test]
    fn the_header_of_the_file_chosen_gives_its_verdict() {
        let exotic = HeaderFacts {
            tensor_types: vec![142],
            ..gguf_chat_header()
        };

        assert_eq!(
            check(
                &with_header(Some(FileHeader::Read(gguf_chat_header()))),
                &gguf()
            ),
            Ok(Some(Verdict::Usable))
        );
        assert_eq!(
            check(&with_header(Some(FileHeader::Read(exotic))), &gguf()),
            Ok(Some(Verdict::Unusable(Reason::UnknownTensorType(
                "142".to_owned()
            ))))
        );
    }

    #[test]
    fn a_header_too_long_to_read_gives_no_verdict() {
        assert_eq!(check(&with_header(None), &gguf()), Ok(None));
    }

    #[test]
    fn only_a_gguf_file_has_a_header_to_read() {
        let catalog = FakeModelCatalog::default();
        let safetensors = package(ModelFormat::Safetensors, &["model.safetensors"]);

        assert_eq!(check(&catalog, &safetensors), Ok(None));
        assert!(catalog.headers_read().is_empty());
    }

    #[test]
    fn a_catalogue_out_of_reach_is_an_error() {
        assert_eq!(
            check(&FakeModelCatalog::failing(CatalogError::Offline), &gguf()),
            Err(ApplicationError::Catalog(CatalogError::Offline))
        );
    }
}
