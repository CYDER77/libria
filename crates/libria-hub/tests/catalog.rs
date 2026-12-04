//! What the Hugging Face catalogue does beyond the `ModelCatalog`
//! contract: what it asks the hub, what it leaves out, and how the hub's
//! failures reach the application. Against a fake hub on this machine.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod support;

use std::num::NonZeroUsize;
use std::time::Duration;

use libria_application::contract::model_catalog::{CatalogContent, CatalogRepository};
use libria_application::ports::{CatalogError, ModelCatalog, PageCursor, PageRequest};
use libria_domain::{GitBlobSha1, ModelFile, ModelFormat, RemoteModel, RepositoryId, Sha256};
use libria_hub::{HubCatalog, HubClient, HubOptions};
use support::FakeHub;

const SHA256: &str = "4a4a4a4a4a4a4a4a4a4a4a4a4a4a4a4a4a4a4a4a4a4a4a4a4a4a4a4a4a4a4a4a";

fn repository_id() -> RepositoryId {
    RepositoryId::new("Qwen/Qwen2.5-0.5B-Instruct-GGUF").unwrap()
}

/// One repository with one GGUF file.
fn content() -> CatalogContent {
    CatalogContent {
        repositories: vec![CatalogRepository {
            model: RemoteModel {
                repository: repository_id(),
                licence: Some("apache-2.0".to_owned()),
                downloads: 2_754,
                gated: false,
                formats: vec![ModelFormat::Gguf],
                architecture: None,
            },
            files: vec![
                ModelFile::new(
                    "qwen2.5-0.5b-instruct-q4_k_m.gguf",
                    491_400_032,
                    Sha256::from_hex(SHA256).unwrap(),
                )
                .unwrap(),
            ],
        }],
    }
}

fn catalog(options: &HubOptions) -> HubCatalog {
    HubCatalog::new(HubClient::new(options).unwrap())
}

fn catalog_of(hub: &FakeHub) -> HubCatalog {
    catalog(&support::options(&hub.endpoint()))
}

fn first_page() -> PageRequest {
    PageRequest {
        size: NonZeroUsize::new(20).unwrap(),
        after: None,
    }
}

fn listed(catalog: &HubCatalog) -> Vec<String> {
    catalog
        .search("", None, &first_page())
        .unwrap()
        .items
        .into_iter()
        .map(|model| model.repository.as_str().to_owned())
        .collect()
}

#[test]
fn a_search_for_gguf_asks_the_hub_for_gguf_repositories_most_downloaded_first() {
    let hub = FakeHub::start().with_catalog(&content());

    catalog_of(&hub)
        .search("qwen", Some(ModelFormat::Gguf), &first_page())
        .unwrap();

    let requests = hub.requests();
    assert_eq!(requests.len(), 1);
    let request = &requests[0];
    assert_eq!(request.path, "/api/models");
    assert_eq!(request.parameter("search"), Some("qwen"));
    assert_eq!(request.parameter("filter"), Some("gguf"));
    assert_eq!(request.parameter("pipeline_tag"), None);
    assert_eq!(request.parameter("sort"), Some("downloads"));
}

#[test]
fn a_search_for_safetensors_asks_for_text_generation_models_with_safetensors_files() {
    let hub = FakeHub::start().with_catalog(&content());

    catalog_of(&hub)
        .search("qwen", Some(ModelFormat::Safetensors), &first_page())
        .unwrap();

    let requests = hub.requests();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].parameter("filter"), Some("safetensors"));
    assert_eq!(
        requests[0].parameter("pipeline_tag"),
        Some("text-generation")
    );
    assert_eq!(requests[0].parameter("sort"), Some("downloads"));
}

#[test]
fn a_search_in_any_format_asks_the_hub_once_per_format() {
    let hub = FakeHub::start().with_catalog(&content());

    catalog_of(&hub)
        .search("qwen", None, &first_page())
        .unwrap();

    let mut filters: Vec<_> = hub
        .requests()
        .iter()
        .map(|request| request.parameter("filter").map(str::to_owned))
        .collect();
    filters.sort();
    assert_eq!(
        filters,
        [Some("gguf".to_owned()), Some("safetensors".to_owned())]
    );
}

#[test]
fn a_search_asks_for_each_repository_s_configuration_to_name_its_architecture() {
    let hub = FakeHub::start().with_catalog(&content());

    catalog_of(&hub)
        .search("", Some(ModelFormat::Gguf), &first_page())
        .unwrap();

    assert_eq!(hub.requests()[0].parameter("config"), Some("true"));
}

#[test]
fn a_blank_search_sends_no_search_text() {
    let hub = FakeHub::start().with_catalog(&content());

    catalog_of(&hub).search("", None, &first_page()).unwrap();

    assert!(
        hub.requests()
            .iter()
            .all(|request| request.parameter("search").is_none())
    );
}

#[test]
fn a_repository_whose_id_has_no_owner_is_left_out() {
    let hub = FakeHub::start().with_catalog(&content()).with_file(
        "gpt2",
        "gpt2.gguf",
        1_000,
        Some(SHA256),
    );

    assert_eq!(listed(&catalog_of(&hub)), [repository_id().as_str()]);
}

#[test]
fn a_file_kept_in_git_rather_than_git_lfs_comes_with_its_git_blob_id() {
    let blob = "691f1cf4eca6fa4865727d25337367d171a0826d";
    let hub = FakeHub::start().with_catalog(&content()).with_git_file(
        repository_id().as_str(),
        "config.json",
        44,
        blob,
    );

    let files = catalog_of(&hub).list_files(&repository_id()).unwrap();

    let mut expected = content().repositories[0].files.clone();
    expected.push(ModelFile::new("config.json", 44, GitBlobSha1::from_hex(blob).unwrap()).unwrap());
    assert_eq!(files, expected);
}

#[test]
fn a_file_whose_checksum_is_not_hexadecimal_is_left_out() {
    let hub = FakeHub::start()
        .with_catalog(&content())
        .with_git_file(repository_id().as_str(), "odd.json", 10, "not a blob id")
        .with_file(
            repository_id().as_str(),
            "odd.gguf",
            1_000,
            Some("not a sha-256"),
        );

    let files = catalog_of(&hub).list_files(&repository_id()).unwrap();

    assert_eq!(files, content().repositories[0].files);
}

#[test]
fn a_cursor_this_catalogue_did_not_make_is_refused() {
    let hub = FakeHub::start().with_catalog(&content());
    let page = PageRequest {
        after: Some(PageCursor::new("eyJjdXJzb3IiOjF9")),
        ..first_page()
    };

    let result = catalog_of(&hub).search("", None, &page);

    assert!(
        matches!(result, Err(CatalogError::Unavailable(_))),
        "{result:?}"
    );
}

#[test]
fn an_unreachable_hub_is_offline() {
    let catalog = catalog(&support::options(&FakeHub::unreachable_endpoint()));

    assert_eq!(
        catalog.search("", None, &first_page()),
        Err(CatalogError::Offline)
    );
    assert_eq!(
        catalog.list_files(&repository_id()),
        Err(CatalogError::Offline)
    );
}

#[test]
fn a_hub_that_does_not_answer_in_time_has_timed_out() {
    let hub = FakeHub::start().with_catalog(&content()).silent();
    let catalog = catalog(&HubOptions {
        read_timeout: Duration::from_millis(300),
        ..support::options(&hub.endpoint())
    });

    assert_eq!(
        catalog.search("", None, &first_page()),
        Err(CatalogError::TimedOut)
    );
    assert_eq!(
        catalog.list_files(&repository_id()),
        Err(CatalogError::TimedOut)
    );
}

#[test]
fn a_hub_refusing_too_many_requests_is_rate_limited() {
    let hub = FakeHub::start()
        .with_catalog(&content())
        .refusing_too_many_requests();
    let catalog = catalog_of(&hub);

    // hf-hub does not read how long the hub asks to wait when it lists
    // models; the file listing, asked directly, does.
    assert_eq!(
        catalog.search("", None, &first_page()),
        Err(CatalogError::RateLimited { retry_after: None })
    );
    assert_eq!(
        catalog.list_files(&repository_id()),
        Err(CatalogError::RateLimited {
            retry_after: Some(Duration::from_secs(7))
        })
    );
}
