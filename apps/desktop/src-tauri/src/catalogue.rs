//! The [`Catalogue`]: the model catalogue as the commands reach it, to
//! search it and list a repository's files. Its calls go over the network
//! and take as long as the catalogue does, so they run on Tauri's thread
//! pool for blocking work, never on the worker's coordinator, which must
//! answer at once.

use std::num::NonZeroUsize;
use std::sync::Arc;

use libria_application::account::TokenKeeper;
use libria_application::ports::{
    EngineDescription, ModelCatalog, ModelDownloader, PageCursor, PageRequest, SystemMemory,
};
use libria_application::use_cases::{self, EngineDescriptions, FileJudge};
use libria_domain::{RemoteModel, RepositoryId};

use crate::account::token_kept;
use crate::error_code::code_of;
use crate::{
    CheckedFileView, DownloadRequestView, ErrorCode, FormatView, QualityView, RemoteModelView,
    RepositoryFilesView, SearchPageView,
};

/// How many repositories a page of results holds: a screenful, give or
/// take, so the first answer comes quickly.
const PAGE_SIZE: NonZeroUsize = match NonZeroUsize::new(20) {
    Some(size) => size,
    None => NonZeroUsize::MIN,
};

/// Gives the address of a repository's page on the catalogue's site.
type PageAddress = Box<dyn Fn(&RepositoryId) -> String + Send + Sync>;

/// What the engines of this version of LibrIA can run, which tells, before
/// a download, whether LibrIA can chat with a model of the catalogue. Each
/// engine's crate describes its own.
///
/// `Sync`, beside `Send`, lets several commands ask them at the same time.
pub struct Engines {
    /// What llama.cpp runs.
    pub gguf: Box<dyn EngineDescription + Send + Sync>,
    /// What candle runs.
    pub safetensors: Box<dyn EngineDescription + Send + Sync>,
}

impl Engines {
    /// The engines, as the use cases take them.
    fn descriptions(&self) -> EngineDescriptions<'_> {
        EngineDescriptions {
            gguf: self.gguf.as_ref(),
            safetensors: self.safetensors.as_ref(),
        }
    }
}

/// The catalogue, the computer's memory, and a downloader that only
/// measures the files left by earlier downloads. Shared by every command
/// (`Sync`), each call blocking until the catalogue answers.
pub struct Catalogue {
    catalog: Box<dyn ModelCatalog + Send + Sync>,
    memory: Box<dyn SystemMemory + Send + Sync>,
    downloads: Box<dyn ModelDownloader + Send + Sync>,
    page_url: PageAddress,
    engines: Engines,
    keeper: Arc<TokenKeeper>,
}

impl Catalogue {
    /// A catalogue searching `catalog`, telling files apart by whether
    /// they fit in `memory`, finding what earlier downloads left of them
    /// with `downloads` (on the folder the worker downloads to), naming
    /// each repository's page with `page_url`, and telling whether LibrIA
    /// can run a model by what its `engines` run. Whether a gated repository
    /// may open depends on the token `keeper` keeps.
    pub fn new(
        catalog: impl ModelCatalog + Send + Sync + 'static,
        memory: impl SystemMemory + Send + Sync + 'static,
        downloads: impl ModelDownloader + Send + Sync + 'static,
        page_url: impl Fn(&RepositoryId) -> String + Send + Sync + 'static,
        engines: Engines,
        keeper: Arc<TokenKeeper>,
    ) -> Self {
        Self {
            catalog: Box::new(catalog),
            memory: Box::new(memory),
            downloads: Box::new(downloads),
            page_url: Box::new(page_url),
            engines,
            keeper,
        }
    }

    /// The address of the page of `repository` ("owner/name") on the
    /// catalogue's site, where the user accepts its terms.
    pub fn repository_page(&self, repository: &str) -> Result<String, ErrorCode> {
        let repository = RepositoryId::new(repository).map_err(ErrorCode::from)?;
        Ok((self.page_url)(&repository))
    }

    /// One page of the repositories whose name contains `text` (every one,
    /// most downloaded first, when it is blank), offering a model in
    /// `format` (in any format when `None`), starting `after` the cursor a
    /// previous page gave, or at the first one. Each comes with whether
    /// LibrIA can run it, from what the search tells: no request more.
    pub fn search(
        &self,
        text: &str,
        format: Option<FormatView>,
        after: Option<String>,
    ) -> Result<SearchPageView, ErrorCode> {
        let request = PageRequest {
            size: PAGE_SIZE,
            after: after.map(PageCursor::new),
        };
        let format = format.map(Into::into);
        let page = use_cases::search_models(self.catalog.as_ref(), text, format, &request)
            .map_err(code_of)?;
        let engines = self.engines.descriptions();
        let has_token = self.token_for(&page.items);
        Ok(SearchPageView::new(
            page,
            &self.page_url,
            |model, format| use_cases::judge_found(engines.of(format), model, has_token),
        ))
    }

    /// Whether the user has a token for those of `models` that are gated.
    /// The keychain is not opened when none is.
    fn token_for(&self, models: &[RemoteModel]) -> bool {
        models.iter().any(|model| model.facts.gated) && self.has_token()
    }

    fn has_token(&self) -> bool {
        token_kept(&self.keeper).is_some()
    }

    /// The files of `repository` ("owner/name"), smallest first, with
    /// whether LibrIA can run each, whether it fits in memory and what
    /// earlier downloads left of it.
    pub fn list_files(&self, repository: &str) -> Result<RepositoryFilesView, ErrorCode> {
        let repository = RepositoryId::new(repository).map_err(ErrorCode::from)?;
        let files = use_cases::list_model_files(
            self.catalog.as_ref(),
            &self.engines.descriptions(),
            self.memory.as_ref(),
            self.downloads.as_ref(),
            &repository,
        )
        .map_err(code_of)?;
        Ok(RepositoryFilesView::from(&files))
    }

    /// The few GGUF versions of the model of `repository` ("owner/name")
    /// that LibrIA may run, the most downloaded first, as a search gives
    /// them.
    pub fn gguf_versions(&self, repository: &str) -> Result<Vec<RemoteModelView>, ErrorCode> {
        let repository = RepositoryId::new(repository).map_err(ErrorCode::from)?;
        let engines = self.engines.descriptions();
        let versions =
            use_cases::gguf_versions(self.catalog.as_ref(), engines.gguf, &repository, &|| {
                self.has_token()
            })
            .map_err(code_of)?;
        let has_token = self.token_for(&versions);
        Ok(versions
            .iter()
            .map(|version| {
                RemoteModelView::new(
                    version,
                    (self.page_url)(&version.repository),
                    |model, format| use_cases::judge_found(engines.of(format), model, has_token),
                )
            })
            .collect())
    }

    /// What the first bytes of `file` itself tell of it, a few megabytes read
    /// from the catalogue: whether LibrIA can run it, and how much of the
    /// model's precision it keeps. `None` when they tell nothing.
    pub fn check_file(
        &self,
        file: &DownloadRequestView,
    ) -> Result<Option<CheckedFileView>, ErrorCode> {
        let judge = FileJudge {
            engine: self.engines.gguf.as_ref(),
            memory: self.memory.as_ref(),
        };
        let judged = use_cases::check_remote_file(self.catalog.as_ref(), &judge, &file.package()?)
            .map_err(code_of)?;
        Ok(judged.map(|judged| CheckedFileView {
            verdict: (&judged.verdict).into(),
            quality: judged.quality.map(QualityView::from),
        }))
    }
}

#[cfg(test)]
mod tests {
    use libria_application::fakes::{
        FakeEngineDescription, FakeModelCatalog, FakeModelDownloader, FakeSecretStore,
        FakeSystemMemory, gguf_abilities, gguf_chat_header,
    };
    use libria_application::ports::{CatalogError, SavedToken, SecretStoreError};
    use libria_domain::{
        AccessRefusal, AccessToken, CatalogAccount, CatalogTemplate, ChatTemplate, EngineAbilities,
        FileHeader, FormatFacts, HeaderFacts, ModelFile, ModelFormat, RemoteFile, RepositoryFacts,
        Sha256, WeightsSize,
    };

    use super::*;
    use crate::views::{MemoryFitView, PackageFileView, VerdictView, WarningView};

    /// Engines that run Qwen 2, in both formats.
    fn engines() -> Engines {
        let gguf = gguf_abilities();
        let safetensors = EngineAbilities {
            format: ModelFormat::Safetensors,
            not_chat_architectures: Vec::new(),
            ..gguf.clone()
        };
        Engines {
            gguf: Box::new(FakeEngineDescription::new(gguf)),
            safetensors: Box::new(FakeEngineDescription::new(safetensors)),
        }
    }

    const GIB: u64 = 1024 * 1024 * 1024;

    /// What the catalogue says of a chat model of `architecture`.
    fn chat(architecture: &str) -> FormatFacts {
        FormatFacts {
            architecture: Some(architecture.to_owned()),
            chat_template: CatalogTemplate::Present(ChatTemplate::new("{{ messages }}")),
            ..FormatFacts::default()
        }
    }

    /// A repository with a GGUF file of `architecture`.
    fn gguf(id: &str, architecture: &str) -> RemoteModel {
        RemoteModel {
            repository: RepositoryId::new(id).unwrap(),
            licence: Some("apache-2.0".to_owned()),
            downloads: 1_000,
            formats: vec![ModelFormat::Gguf],
            file_names: vec!["model-Q4_K_M.gguf".to_owned()],
            facts: RepositoryFacts {
                gguf: chat(architecture),
                ..RepositoryFacts::default()
            },
        }
    }

    /// A repository with a safetensors model of `architecture`.
    fn safetensors(id: &str, architecture: &str) -> RemoteModel {
        let names = [
            "model.safetensors",
            "config.json",
            "tokenizer.json",
            "tokenizer_config.json",
        ];
        RemoteModel {
            formats: vec![ModelFormat::Safetensors],
            file_names: names.map(str::to_owned).to_vec(),
            facts: RepositoryFacts {
                safetensors: chat(architecture),
                ..RepositoryFacts::default()
            },
            ..gguf(id, "")
        }
    }

    fn repository() -> RepositoryId {
        RepositoryId::new("Qwen/Qwen2.5-7B-Instruct-GGUF").unwrap()
    }

    fn file(name: &str, size_bytes: u64) -> ModelFile {
        ModelFile::new(
            name,
            size_bytes,
            Sha256::from_hex(&"ab".repeat(32)).unwrap(),
        )
        .unwrap()
    }

    fn page_url(repository: &RepositoryId) -> String {
        format!("https://hub.example/{}", repository.as_str())
    }

    fn catalogue_of(catalog: FakeModelCatalog, downloads: FakeModelDownloader) -> Catalogue {
        catalogue_with(catalog, downloads, FakeSecretStore::default())
    }

    /// The same, for a user whose token is in `keychain`.
    fn catalogue_with(
        catalog: FakeModelCatalog,
        downloads: FakeModelDownloader,
        keychain: FakeSecretStore,
    ) -> Catalogue {
        Catalogue::new(
            catalog,
            FakeSystemMemory::with_available(10 * GIB).out_of(16 * GIB),
            downloads,
            page_url,
            engines(),
            Arc::new(TokenKeeper::new(keychain)),
        )
    }

    /// A catalogue of 25 Qwen repositories, numbered from 0.
    fn catalogue_of_25() -> Catalogue {
        let models = (0..25)
            .map(|number| gguf(&format!("Qwen/Model-{number}"), "qwen2"))
            .collect();
        catalogue_of(
            FakeModelCatalog::with_models(models),
            FakeModelDownloader::default(),
        )
    }

    #[test]
    fn a_search_gives_a_page_of_twenty_results_and_the_cursor_to_the_next() {
        let catalogue = catalogue_of_25();

        let first = catalogue.search("qwen", None, None).unwrap();
        let second = catalogue.search("qwen", None, first.next.clone()).unwrap();

        assert_eq!(first.models.len(), 20);
        assert_eq!(first.models[0].repository, "Qwen/Model-0");
        assert_eq!(first.models[0].page_url, "https://hub.example/Qwen/Model-0");
        assert_eq!(second.models.len(), 5);
        assert_eq!(second.models[0].repository, "Qwen/Model-20");
        assert_eq!(second.next, None);
    }

    /// The verdict on each format `model` offers.
    fn verdicts_of(model: &RemoteModelView) -> Vec<(FormatView, VerdictView)> {
        model
            .offers
            .iter()
            .map(|offer| (offer.format, offer.verdict.clone()))
            .collect()
    }

    /// The verdict on a model refused with `code`, naming `name`.
    fn unusable(code: ErrorCode, name: Option<&str>) -> VerdictView {
        VerdictView::Unusable {
            reason: crate::ReasonView {
                code,
                name: name.map(str::to_owned),
                needed_bytes: None,
                available_bytes: None,
            },
        }
    }

    const USABLE: VerdictView = VerdictView::Usable {
        warnings: Vec::new(),
    };

    #[test]
    fn a_search_in_one_format_gives_the_repositories_offering_it_and_their_verdict() {
        let catalogue = catalogue_of(
            FakeModelCatalog::with_models(vec![
                gguf("Qwen/Qwen2.5-0.5B-Instruct-GGUF", "qwen2"),
                safetensors("Qwen/Qwen2.5-0.5B-Instruct", "qwen2"),
                safetensors("state-spaces/mamba-130m", "mamba"),
            ]),
            FakeModelDownloader::default(),
        );

        let page = catalogue
            .search("", Some(FormatView::Safetensors), None)
            .unwrap();

        let found: Vec<_> = page
            .models
            .iter()
            .map(|model| (model.repository.as_str(), verdicts_of(model)))
            .collect();
        let mamba = unusable(ErrorCode::UnsupportedArchitecture, Some("mamba"));
        assert_eq!(
            found,
            [
                (
                    "Qwen/Qwen2.5-0.5B-Instruct",
                    vec![(FormatView::Safetensors, USABLE)]
                ),
                (
                    "state-spaces/mamba-130m",
                    vec![(FormatView::Safetensors, mamba)]
                ),
            ]
        );
    }

    #[test]
    fn a_search_says_of_each_gguf_repository_whether_libria_can_run_it() {
        let mut split = gguf("Qwen/Qwen4-235B-GGUF", "qwen2");
        split.file_names = vec![
            "model-Q4_K_M-00001-of-00002.gguf".to_owned(),
            "model-Q4_K_M-00002-of-00002.gguf".to_owned(),
        ];
        let mut cut = split.clone();
        cut.file_names.truncate(1);
        let mut gated = gguf("meta-llama/Llama-GGUF", "qwen2");
        gated.facts.gated = true;
        let mut unread = gguf("someone/Unread-GGUF", "");
        unread.facts = RepositoryFacts::default();
        let catalogue = catalogue_of(
            FakeModelCatalog::with_models(vec![
                gguf("Qwen/Qwen2.5-0.5B-Instruct-GGUF", "qwen2"),
                gguf("unsloth/Inkling-2-Mini-GGUF", "inkling2_loop"),
                gguf("nomic-ai/nomic-embed-text-v1.5-GGUF", "bert"),
                split,
                cut,
                gated,
                unread,
            ]),
            FakeModelDownloader::default(),
        );

        let page = catalogue.search("", Some(FormatView::Gguf), None).unwrap();

        let found: Vec<_> = page.models.iter().flat_map(verdicts_of).collect();
        let expected = [
            USABLE,
            unusable(ErrorCode::UnsupportedArchitecture, Some("inkling2_loop")),
            unusable(ErrorCode::NotChatModel, Some("bert")),
            USABLE,
            unusable(ErrorCode::IncompleteModel, None),
            unusable(ErrorCode::TokenMissing, None),
            VerdictView::NotJudged,
        ];
        assert_eq!(found, expected.map(|verdict| (FormatView::Gguf, verdict)));
    }

    /// A keychain that keeps a token.
    fn keychain() -> FakeSecretStore {
        FakeSecretStore::holding(SavedToken {
            token: AccessToken::new("hf_nico").unwrap(),
            account: CatalogAccount {
                name: "nico".to_owned(),
                reads_gated: true,
            },
        })
    }

    #[test]
    fn with_a_token_a_gated_repository_is_to_be_opened_to_know() {
        let mut gated = gguf("meta-llama/Llama-GGUF", "qwen2");
        gated.facts.gated = true;
        let search = |keychain| {
            let catalog = FakeModelCatalog::with_models(vec![gated.clone()]);
            let catalogue = catalogue_with(catalog, FakeModelDownloader::default(), keychain);
            let page = catalogue.search("", None, None).unwrap();
            page.models[0].offers[0].verdict.clone()
        };

        assert_eq!(search(keychain()), VerdictView::NotJudged);
        // A keychain that does not answer gives no token.
        assert_eq!(
            search(FakeSecretStore::failing(SecretStoreError::Locked)),
            unusable(ErrorCode::TokenMissing, None)
        );
    }

    /// A GPTQ repository and two GGUF versions of the model it was made
    /// from, the second gated.
    fn compressed_and_its_versions() -> FakeModelCatalog {
        let original = RepositoryId::new("Qwen/Qwen2.5-7B-Instruct").unwrap();
        let mut compressed = safetensors("Qwen/Qwen2.5-7B-Instruct-GPTQ-Int4", "qwen2");
        compressed.facts.safetensors.quantization_method = Some("gptq".to_owned());
        let mut gated = gguf("someone/Gated-GGUF", "qwen2");
        gated.facts.gated = true;
        let mut models = vec![
            compressed,
            gguf("Qwen/Qwen2.5-7B-Instruct-GGUF", "qwen2"),
            gated,
        ];
        for model in &mut models {
            model.facts.quantized_from = Some(original.clone());
        }
        FakeModelCatalog::with_models(models)
    }

    #[test]
    fn a_compressed_model_is_refused_and_its_gguf_versions_come_as_in_a_search() {
        let catalogue = catalogue_with(
            compressed_and_its_versions(),
            FakeModelDownloader::default(),
            keychain(),
        );

        let found = catalogue.search("GPTQ", None, None).unwrap();
        let versions = catalogue
            .gguf_versions("Qwen/Qwen2.5-7B-Instruct-GPTQ-Int4")
            .unwrap();

        assert_eq!(
            verdicts_of(&found.models[0]),
            [(
                FormatView::Safetensors,
                unusable(ErrorCode::UnsupportedQuantization, Some("gptq"))
            )]
        );
        let versions: Vec<_> = versions
            .iter()
            .map(|version| (version.page_url.as_str(), verdicts_of(version)))
            .collect();
        assert_eq!(
            versions,
            [
                (
                    "https://hub.example/Qwen/Qwen2.5-7B-Instruct-GGUF",
                    vec![(FormatView::Gguf, USABLE)]
                ),
                // To be opened to know whether the user may read it.
                (
                    "https://hub.example/someone/Gated-GGUF",
                    vec![(FormatView::Gguf, VerdictView::NotJudged)]
                ),
            ]
        );
    }

    #[test]
    fn a_search_that_finds_no_gated_repository_leaves_the_keychain_alone() {
        let keychain = keychain();
        let catalog = FakeModelCatalog::with_models(vec![gguf("Qwen/Qwen2.5-GGUF", "qwen2")]);
        let catalogue = catalogue_with(catalog, FakeModelDownloader::default(), keychain.clone());

        catalogue.search("", None, None).unwrap();

        assert_eq!(keychain.reads(), 0);
    }

    #[test]
    fn opening_a_gated_repository_says_why_it_is_closed_before_any_download() {
        let catalog = FakeModelCatalog::default()
            .with_files(repository(), vec![file("small-q4_k_m.gguf", 4 * GIB)])
            .with_facts(
                repository(),
                RepositoryFacts {
                    gated: true,
                    ..RepositoryFacts::default()
                },
            )
            .with_access(repository(), Err(AccessRefusal::TermsNotAccepted));
        let catalogue = catalogue_of(catalog, FakeModelDownloader::default());

        assert_eq!(
            catalogue.list_files(repository().as_str()).map(drop),
            Err(ErrorCode::TermsNotAccepted)
        );
        assert_eq!(
            catalogue.repository_page(repository().as_str()),
            Ok("https://hub.example/Qwen/Qwen2.5-7B-Instruct-GGUF".to_owned())
        );
    }

    #[test]
    fn a_repository_s_files_say_whether_they_can_be_run_fit_and_what_was_left_of_them() {
        let partial = file("small-q4_k_m.gguf", 4 * GIB);
        let downloads = FakeModelDownloader::default().with_partial_file(
            &RemoteFile {
                repository: repository(),
                file: partial.clone(),
            },
            GIB,
        );
        let catalog = FakeModelCatalog::default()
            .with_files(
                repository(),
                vec![
                    file("huge-f16.gguf", 30 * GIB),
                    file("large-q4_k_l.gguf", 12 * GIB),
                    partial,
                    file("mmproj-f16.gguf", GIB),
                ],
            )
            .with_facts(
                repository(),
                RepositoryFacts {
                    gguf: chat("qwen2"),
                    ..RepositoryFacts::default()
                },
            );

        let listed = catalogue_of(catalog, downloads)
            .list_files("Qwen/Qwen2.5-7B-Instruct-GGUF")
            .unwrap();

        assert_eq!(listed.available_memory, Some(10 * GIB));
        let summary: Vec<_> = listed
            .files
            .iter()
            .map(|file| (file.name.as_str(), file.memory_fit, file.partial_bytes))
            .collect();
        assert_eq!(
            summary,
            [
                ("small-q4_k_m.gguf", Some(MemoryFitView::Fits), GIB),
                ("large-q4_k_l.gguf", Some(MemoryFitView::TooLarge), 0),
                ("huge-f16.gguf", Some(MemoryFitView::TooLarge), 0),
            ]
        );
        assert_eq!(listed.files[0].verdict, USABLE);
        // Larger than the free memory only: other programs can be closed.
        assert_eq!(
            listed.files[1].verdict,
            VerdictView::Usable {
                warnings: vec![WarningView::TightMemory]
            }
        );
        // Larger than all the memory of the computer.
        let VerdictView::Unusable { reason } = &listed.files[2].verdict else {
            panic!("{:?}", listed.files[2].verdict);
        };
        assert_eq!(reason.code, ErrorCode::NotEnoughMemory);
        assert_eq!(reason.available_bytes, Some(16 * GIB));
        let set_aside: Vec<_> = listed
            .set_aside
            .iter()
            .map(|file| (file.name.as_str(), file.reason.code))
            .collect();
        assert_eq!(set_aside, [("mmproj-f16.gguf", ErrorCode::CompanionFile)]);
    }

    /// What the page sends to check, then download, a file of the catalogue.
    fn request(format: FormatView, name: &str) -> DownloadRequestView {
        DownloadRequestView {
            repository: repository().as_str().to_owned(),
            format,
            files: vec![PackageFileView::from(&file(name, GIB))],
            licence: None,
        }
    }

    /// The catalogue where `model.gguf` starts with `header`; `None` for
    /// one too long to read.
    fn catalogue_with_header(header: Option<HeaderFacts>) -> Catalogue {
        let model = RemoteFile {
            repository: repository(),
            file: file("model.gguf", GIB),
        };
        let catalog = FakeModelCatalog::default().with_header(&model, header.map(FileHeader::Read));
        catalogue_of(catalog, FakeModelDownloader::default())
    }

    #[test]
    fn a_file_the_catalogue_says_too_little_of_is_judged_by_its_own_header() {
        let unreadable = HeaderFacts {
            tensor_types: vec![142],
            ..gguf_chat_header()
        };
        let coarse = HeaderFacts {
            // 2.5 bits per weight.
            layer_weights: WeightsSize {
                count: 16,
                bytes: 5,
            },
            ..gguf_chat_header()
        };
        let checked = |verdict, quality| Some(CheckedFileView { verdict, quality });
        let cases = [
            (Some(gguf_chat_header()), checked(USABLE, None)),
            (
                Some(unreadable),
                checked(
                    unusable(ErrorCode::UnsupportedQuantization, Some("142")),
                    None,
                ),
            ),
            (
                Some(coarse),
                checked(
                    VerdictView::Usable {
                        warnings: vec![WarningView::CoarseQuantization],
                    },
                    Some(QualityView::Coarse),
                ),
            ),
            // Too long to read: what the listing said stands.
            (None, None),
        ];

        for (header, expected) in cases {
            let catalogue = catalogue_with_header(header.clone());

            let checked = catalogue.check_file(&request(FormatView::Gguf, "model.gguf"));

            assert_eq!(checked, Ok(expected), "{header:?}");
        }
    }

    #[test]
    fn a_safetensors_model_has_no_header_to_check() {
        // Asking the catalogue would fail: nothing is asked.
        let catalogue = catalogue_of(
            FakeModelCatalog::failing(CatalogError::Offline),
            FakeModelDownloader::default(),
        );

        let checked = catalogue.check_file(&request(FormatView::Safetensors, "model.safetensors"));

        assert_eq!(checked, Ok(None));
    }

    #[test]
    fn a_catalogue_out_of_reach_is_reported_as_offline() {
        let catalogue = catalogue_of(
            FakeModelCatalog::failing(CatalogError::Offline),
            FakeModelDownloader::default(),
        );

        assert_eq!(catalogue.search("", None, None), Err(ErrorCode::Offline));
        assert_eq!(
            catalogue.list_files("Qwen/Qwen2.5-7B-Instruct-GGUF"),
            Err(ErrorCode::Offline)
        );
        assert_eq!(
            catalogue.gguf_versions("Qwen/Qwen2.5-7B-Instruct"),
            Err(ErrorCode::Offline)
        );
        assert_eq!(
            catalogue.check_file(&request(FormatView::Gguf, "model.gguf")),
            Err(ErrorCode::Offline)
        );
    }

    #[test]
    fn a_repository_the_catalogue_does_not_have_is_not_found() {
        let catalogue = catalogue_of_25();

        assert_eq!(
            catalogue.list_files("Qwen/Missing"),
            Err(ErrorCode::RepositoryNotFound)
        );
        assert_eq!(
            catalogue.list_files("not a repository"),
            Err(ErrorCode::RepositoryNotFound)
        );
    }
}
