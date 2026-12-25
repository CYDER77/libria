//! Tests against the real Hugging Face hub, on one tiny public repository
//! of llama.cpp's maintainers: `ggml-org/tiny-llamas`, whose
//! `stories260K.gguf` weighs about 1 MB; and on the small files of a
//! public safetensors model, `Qwen/Qwen2.5-0.5B-Instruct`, and the headers
//! of a small split one, `ngxson/tinyllama_split_test`; and on what the hub
//! tells of a gated repository to who has no token, and of compressed
//! models and their GGUF versions. They need the network, so they are ignored by default: run them with `just test-hub`.
//!
//! They check what the fake hub of the other tests cannot: that the real
//! hub still answers the way this crate expects.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::num::NonZeroUsize;
use std::ops::ControlFlow;

use libria_application::ports::{
    CatalogAccounts, CatalogError, DownloadError, DownloadOutcome, ModelCatalog, ModelDownloader,
    PageRequest,
};
use libria_domain::{
    AccessRefusal, AccessToken, CandidateForm, CatalogTemplate, Checksum, ConversationMemory,
    DownloadProgress, FileHeader, ModelFile, ModelFormat, ModelPackage, RemoteFile, RemotePackage,
    RepositoryId, Sha256,
};
use libria_hub::{HubAccounts, HubCatalog, HubClient, HubDownloader, HubOptions};
use tempfile::TempDir;

const REPOSITORY: &str = "ggml-org/tiny-llamas";
const FILE: &str = "stories260K.gguf";
const FILE_SIZE: u64 = 1_185_376;
const FILE_SHA256: &str = "047bf46455a544931cff6fef14d7910154c56afbc23ab1c5e56a72e69912c04b";

/// A public safetensors model of the `qwen2` architecture.
const SAFETENSORS_REPOSITORY: &str = "Qwen/Qwen2.5-0.5B-Instruct";

/// A gated repository of GGUF files.
const GATED_REPOSITORY: &str = "google/gemma-3-1b-it-qat-q4_0-gguf";

fn client() -> HubClient {
    HubClient::new(&HubOptions::default()).unwrap()
}

fn repository() -> RepositoryId {
    RepositoryId::new(REPOSITORY).unwrap()
}

fn remote_file(name: &str) -> RemoteFile {
    RemoteFile {
        repository: repository(),
        file: ModelFile::new(name, FILE_SIZE, Sha256::from_hex(FILE_SHA256).unwrap()).unwrap(),
    }
}

#[test]
#[ignore = "needs the network: run with `just test-hub`"]
fn a_search_finds_the_repository_with_its_gated_status() {
    let catalog = HubCatalog::new(client());

    let found = catalog
        .search(REPOSITORY, Some(ModelFormat::Gguf), &first_page())
        .unwrap();

    let model = found
        .items
        .iter()
        .find(|model| model.repository == repository())
        .expect("the repository is not among the results");
    assert!(!model.facts.gated);
    assert!(model.file_names.contains(&FILE.to_owned()));
    assert!(model.offers(ModelFormat::Gguf));
}

fn first_page() -> PageRequest {
    PageRequest {
        size: NonZeroUsize::new(20).unwrap(),
        after: None,
    }
}

#[test]
#[ignore = "needs the network: run with `just test-hub`"]
fn a_gguf_search_gives_the_architecture_the_hub_read_in_its_files() {
    let catalog = HubCatalog::new(client());

    let found = catalog
        .search(REPOSITORY, Some(ModelFormat::Gguf), &first_page())
        .unwrap();

    let model = found
        .items
        .iter()
        .find(|model| model.repository == repository())
        .expect("the repository is not among the results");
    assert_eq!(model.architecture(ModelFormat::Gguf), Some("llama"));
}

#[test]
#[ignore = "needs the network: run with `just test-hub`"]
fn a_gguf_search_leaves_out_a_repository_filed_under_text_to_speech() {
    // Filed under "text-to-speech" on 2026-12-04, and among the most
    // downloaded GGUF repositories.
    let speech = RepositoryId::new("audio-cpp/audio.cpp-gguf").unwrap();
    let catalog = HubCatalog::new(client());

    let found = catalog
        .search("audio.cpp", Some(ModelFormat::Gguf), &first_page())
        .unwrap();

    // Repositories filed under no task are kept: some are found, which
    // shows that the search still finds this kind of repository.
    assert!(
        !found.items.is_empty(),
        "nothing found: pick another repository"
    );
    assert!(
        found.items.iter().all(|model| model.repository != speech),
        "{:?}",
        found.items
    );
}

#[test]
#[ignore = "needs the network: run with `just test-hub`"]
fn a_safetensors_search_finds_a_text_model_with_its_architecture() {
    let catalog = HubCatalog::new(client());
    let wanted = RepositoryId::new(SAFETENSORS_REPOSITORY).unwrap();

    let found = catalog
        .search(
            SAFETENSORS_REPOSITORY,
            Some(ModelFormat::Safetensors),
            &first_page(),
        )
        .unwrap();

    let model = found
        .items
        .iter()
        .find(|model| model.repository == wanted)
        .expect("the repository is not among the results");
    assert!(model.offers(ModelFormat::Safetensors));
    assert_eq!(model.architecture(ModelFormat::Safetensors), Some("qwen2"));
}

#[test]
#[ignore = "needs the network: run with `just test-hub`"]
fn a_compressed_model_names_its_method_and_the_model_whose_gguf_versions_are_found() {
    let catalog = HubCatalog::new(client());
    let original = RepositoryId::new("Qwen/Qwen2.5-7B-Instruct").unwrap();

    for (compressed, method) in [
        ("Qwen/Qwen2.5-7B-Instruct-AWQ", "awq"),
        ("Qwen/Qwen2.5-7B-Instruct-GPTQ-Int4", "gptq"),
    ] {
        let facts = catalog
            .facts(&RepositoryId::new(compressed).unwrap())
            .unwrap();

        assert_eq!(
            facts.safetensors.quantization_method.as_deref(),
            Some(method)
        );
        assert_eq!(
            facts.safetensors.network_class.as_deref(),
            Some("Qwen2ForCausalLM")
        );
        assert_eq!(facts.quantized_from.as_ref(), Some(&original));
    }
    let versions = catalog
        .gguf_versions(&original, NonZeroUsize::new(5).unwrap())
        .unwrap();
    assert_eq!(versions.len(), 5);
    for version in &versions {
        assert!(version.offers(ModelFormat::Gguf), "{version:?}");
        assert_eq!(version.facts.quantized_from.as_ref(), Some(&original));
    }
    assert!(
        versions
            .windows(2)
            .all(|pair| pair[0].downloads >= pair[1].downloads)
    );
}

#[test]
#[ignore = "needs the network: run with `just test-hub`"]
fn the_facts_of_a_repository_come_with_its_chat_template() {
    let catalog = HubCatalog::new(client());

    let facts = catalog
        .facts(&RepositoryId::new(SAFETENSORS_REPOSITORY).unwrap())
        .unwrap();

    assert_eq!(facts.safetensors.architecture.as_deref(), Some("qwen2"));
    assert_eq!(
        facts.safetensors.tensor_types,
        Some(vec!["BF16".to_owned()])
    );
    let CatalogTemplate::Present(template) = facts.safetensors.chat_template else {
        panic!("no chat template: {facts:?}");
    };
    assert!(template.source().contains("<|im_start|>"));
}

#[test]
#[ignore = "needs the network: run with `just test-hub`"]
fn the_header_of_a_file_is_read_through_the_hub_s_download_servers() {
    let catalog = HubCatalog::new(client());

    let header = catalog.read_header(&remote_file(FILE)).unwrap();

    let Some(FileHeader::Read(facts)) = header else {
        panic!("expected a whole header, got {header:?}");
    };
    assert_eq!(facts.architecture.as_deref(), Some("llama"));
    assert!(facts.holds_layers);
}

/// A model llama.cpp's maintainers split into three parts, 30 MB in all.
const SPLIT_REPOSITORY: &str = "ngxson/tinyllama_split_test";

#[test]
#[ignore = "needs the network: run with `just test-hub`"]
fn the_parts_of_a_split_model_make_one_model_and_each_has_its_header() {
    let catalog = HubCatalog::new(client());
    let repository = RepositoryId::new(SPLIT_REPOSITORY).unwrap();

    let files = catalog.list_files(&repository).unwrap();
    let packages = ModelPackage::in_repository(&files);

    assert_eq!(packages.len(), 1, "{packages:?}");
    let package = RemotePackage {
        repository,
        package: packages[0].clone(),
    };
    assert_eq!(package.package.files().len(), 3);
    assert!(package.package.is_split());
    let forms: Vec<CandidateForm> = package
        .files()
        .map(|part| match catalog.read_header(&part).unwrap() {
            Some(FileHeader::Read(facts)) => facts.form,
            header => panic!("{header:?}"),
        })
        .collect();
    assert_eq!(
        forms,
        [
            CandidateForm::Model,
            CandidateForm::Incomplete,
            CandidateForm::Incomplete
        ]
    );
}

#[test]
#[ignore = "needs the network: run with `just test-hub`"]
fn a_small_file_kept_in_git_is_downloaded_and_matches_its_git_blob_id() {
    let catalog = HubCatalog::new(client());
    let repository = RepositoryId::new(SAFETENSORS_REPOSITORY).unwrap();
    let config = catalog
        .list_files(&repository)
        .unwrap()
        .into_iter()
        .find(|file| file.name() == "config.json")
        .expect("no config.json listed");
    assert!(matches!(config.checksum(), Checksum::GitBlobSha1(_)));
    let folder = TempDir::new().unwrap();
    let mut downloader = HubDownloader::new(client(), folder.path());
    let file = RemoteFile {
        repository,
        file: config,
    };

    let result = downloader.download(&file, &mut |_: DownloadProgress| ControlFlow::Continue(()));

    let Ok(DownloadOutcome::Complete(downloaded)) = result else {
        panic!("expected a complete download, got {result:?}");
    };
    assert_eq!(&downloaded.checksum, file.file.checksum());
}

#[test]
#[ignore = "needs the network: run with `just test-hub`"]
fn the_files_come_with_the_size_and_sha256_the_hub_publishes() {
    let catalog = HubCatalog::new(client());

    let files = catalog.list_files(&repository()).unwrap();

    assert!(files.contains(&remote_file(FILE).file), "{files:?}");
    let readme = files.iter().find(|file| file.name() == "README.md");
    assert!(
        readme.is_some_and(|file| matches!(file.checksum(), Checksum::GitBlobSha1(_))),
        "{files:?}"
    );
}

#[test]
#[ignore = "needs the network: run with `just test-hub`"]
fn a_file_is_downloaded_resumed_and_checked() {
    let folder = TempDir::new().unwrap();
    let mut downloader = HubDownloader::new(client(), folder.path());
    let file = remote_file(FILE);
    // Stops once the first bytes arrived: the reports before them only
    // ask, while the hub has not answered yet.
    let cancelled = downloader
        .download(&file, &mut |progress: DownloadProgress| {
            if progress.downloaded_bytes() == 0 {
                ControlFlow::Continue(())
            } else {
                ControlFlow::Break(())
            }
        })
        .unwrap();
    assert_eq!(cancelled, DownloadOutcome::Cancelled);
    let kept = downloader.bytes_on_disk(&file).unwrap();
    assert!(kept > 0);

    let mut least_reported = u64::MAX;
    let result = downloader.download(&file, &mut |progress: DownloadProgress| {
        least_reported = least_reported.min(progress.downloaded_bytes());
        ControlFlow::Continue(())
    });

    let Ok(DownloadOutcome::Complete(downloaded)) = result else {
        panic!("expected a complete download, got {result:?}");
    };
    assert!(least_reported >= kept, "{least_reported} < {kept}");
    assert_eq!(downloaded.checksum.as_hex(), FILE_SHA256);
    assert_eq!(
        std::fs::metadata(&downloaded.path).unwrap().len(),
        FILE_SIZE
    );
}

#[test]
#[ignore = "needs the network: run with `just test-hub`"]
fn a_file_the_hub_does_not_have_is_not_found() {
    let folder = TempDir::new().unwrap();
    let mut downloader = HubDownloader::new(client(), folder.path());

    let result = downloader.download(&remote_file("no-such-file.gguf"), &mut |_| {
        ControlFlow::Continue(())
    });

    assert_eq!(result, Err(DownloadError::NotFound));
}

#[test]
#[ignore = "needs the network: run with `just test-hub`"]
fn what_a_conversation_takes_is_read_without_downloading_the_model() {
    let catalog = HubCatalog::new(client());
    let memory_of = |repository: &str, file: &str| {
        let repository = RepositoryId::new(repository).unwrap();
        let files = catalog.list_files(&repository).unwrap();
        let mut packages = ModelPackage::in_repository(&files).into_iter();
        let package = packages.find(|package| package.name() == file).unwrap();
        catalog
            .conversation_memory(&RemotePackage {
                repository,
                package,
            })
            .unwrap()
    };

    let safetensors = memory_of(SAFETENSORS_REPOSITORY, "model.safetensors");
    let gguf = memory_of(
        "Qwen/Qwen2.5-0.5B-Instruct-GGUF",
        "qwen2.5-0.5b-instruct-q4_k_m.gguf",
    );

    // The same model in both formats: 24 layers of 2 heads of 64 numbers.
    let expected = ConversationMemory {
        bytes_per_token: Some(12 * 1_024),
        trained_context: Some(32_768),
    };
    assert_eq!(safetensors, expected);
    assert_eq!(gguf, expected);
}

/// What the hub answers with a good token is not tested here: no token may
/// be written in a test. The fake hub plays it.
#[test]
#[ignore = "needs the network: run with `just test-hub`"]
fn a_gated_repository_is_refused_without_a_token_and_with_one_the_hub_does_not_know() {
    let gated = RepositoryId::new(GATED_REPOSITORY).unwrap();
    let unknown = AccessToken::new("hf_NotATokenOfAnyone").unwrap();
    let anonymous = HubCatalog::new(client());
    let token = unknown.clone();
    let refused = HubCatalog::new(client().with_token(move || Some(token.clone())));

    assert_eq!(anonymous.check_access(&repository()), Ok(()));
    assert_eq!(
        anonymous.check_access(&gated),
        Err(CatalogError::AccessRefused(AccessRefusal::NoToken))
    );
    assert_eq!(
        refused.check_access(&gated),
        Err(CatalogError::AccessRefused(AccessRefusal::TokenRefused))
    );
    assert!(anonymous.facts(&gated).unwrap().gated);
    // Its checksums are masked, so none of its models can be offered.
    let files = refused.list_files(&gated).unwrap();
    assert!(files.iter().all(|file| !file.name().ends_with(".gguf")));
    assert_eq!(HubAccounts::new(client()).account_of(&unknown), Ok(None));
}
