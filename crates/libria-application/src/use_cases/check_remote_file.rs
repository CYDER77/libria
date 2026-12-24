use libria_domain::{ModelFormat, RemotePackage, Verdict};

use super::judge_repository::FileJudge;
use crate::ApplicationError;
use crate::ports::ModelCatalog;

/// Use case: the user chose `package`, which what the catalogue says was
/// not enough to judge. Reads its header from the catalogue, a few
/// megabytes, and gives the verdict it leads to; `None` when there is
/// nothing more to learn before downloading: the header is too long to
/// read, or the model is a safetensors one, which has none.
/// Of a split model, every part's is read
/// ([`FileJudge::package_verdict`]).
pub fn check_remote_file(
    catalog: &dyn ModelCatalog,
    judge: &FileJudge<'_>,
    package: &RemotePackage,
) -> Result<Option<Verdict>, ApplicationError> {
    if package.package.format() != ModelFormat::Gguf {
        return Ok(None);
    }
    Ok(judge.package_verdict(package, |file| catalog.read_header(file))?)
}

#[cfg(test)]
mod tests {
    use libria_domain::{
        CandidateForm, FileHeader, HeaderFacts, ModelFile, ModelPackage, Reason, RepositoryId,
        Sha256,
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

    /// A model split into three parts.
    fn split() -> RemotePackage {
        package(
            ModelFormat::Gguf,
            &[
                "Q8_0/Bonsai-Q8_0-00001-of-00003.gguf",
                "Q8_0/Bonsai-Q8_0-00002-of-00003.gguf",
                "Q8_0/Bonsai-Q8_0-00003-of-00003.gguf",
            ],
        )
    }

    /// A catalogue where the headers of the parts of [`split`] read as
    /// `headers`, in order.
    fn with_headers(headers: [Option<FileHeader>; 3]) -> FakeModelCatalog {
        split()
            .files()
            .zip(headers)
            .fold(FakeModelCatalog::default(), |catalog, (file, header)| {
                catalog.with_header(&file, header)
            })
    }

    /// The header of a later part, which only tells of its weights.
    fn part_header(tensor_types: Vec<u32>) -> Option<FileHeader> {
        Some(FileHeader::Read(HeaderFacts {
            form: CandidateForm::Incomplete,
            architecture: None,
            chat_template: None,
            tensor_types,
            ..gguf_chat_header()
        }))
    }

    #[test]
    fn every_part_of_a_split_model_is_read_since_each_has_its_own_weights() {
        let first = Some(FileHeader::Read(gguf_chat_header()));
        let known = gguf_chat_header().tensor_types;

        assert_eq!(
            check(
                &with_headers([
                    first.clone(),
                    part_header(known.clone()),
                    part_header(known.clone()),
                ]),
                &split()
            ),
            Ok(Some(Verdict::Usable))
        );
        assert_eq!(
            check(
                &with_headers([first, part_header(known), part_header(vec![142])]),
                &split()
            ),
            Ok(Some(Verdict::Unusable(Reason::UnknownTensorType(
                "142".to_owned()
            ))))
        );
    }

    #[test]
    fn a_split_model_refused_for_its_first_part_is_not_read_further() {
        let voice = HeaderFacts {
            architecture: Some("clip".to_owned()),
            ..gguf_chat_header()
        };
        let catalog = with_headers([Some(FileHeader::Read(voice)), None, None]);

        assert_eq!(
            check(&catalog, &split()),
            Ok(Some(Verdict::Unusable(Reason::NotChatModel(
                "clip".to_owned()
            ))))
        );
        assert_eq!(catalog.headers_read().len(), 1);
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
