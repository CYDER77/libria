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
                safetensors_architecture: None,
                gguf_architecture: Some("qwen2".to_owned()),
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
fn a_search_asks_the_hub_for_each_field_it_reads() {
    let hub = FakeHub::start().with_catalog(&content());

    catalog_of(&hub)
        .search("", Some(ModelFormat::Gguf), &first_page())
        .unwrap();

    let request = &hub.requests()[0];
    let mut expanded = request.parameters("expand");
    expanded.sort_unstable();
    assert_eq!(
        expanded,
        [
            "config",
            "downloads",
            "gated",
            "gguf",
            "pipeline_tag",
            "tags"
        ]
    );
}

/// GGUF repositories, the most downloaded first, one per task of `tasks`
/// in this order; "none" stands for a repository filed under no task.
fn gguf_repositories_for(tasks: &[&str]) -> (CatalogContent, Vec<(String, String)>) {
    let template = content().repositories.remove(0);
    let mut repositories = Vec::new();
    let mut filed = Vec::new();
    for (position, task) in tasks.iter().enumerate() {
        let id = format!("models/{task}-{position}-GGUF");
        let mut repository = template.clone();
        repository.model.repository = RepositoryId::new(&id).unwrap();
        repository.model.downloads = 1_000 - position as u64;
        repositories.push(repository);
        if *task != "none" {
            filed.push((id, (*task).to_owned()));
        }
    }
    (CatalogContent { repositories }, filed)
}

fn hub_filing(content: &CatalogContent, filed: &[(String, String)]) -> FakeHub {
    filed
        .iter()
        .fold(FakeHub::start().with_catalog(content), |hub, (id, task)| {
            hub.filing(id, task)
        })
}

#[test]
fn a_gguf_search_keeps_only_the_repositories_that_write_text_or_say_no_task() {
    let (content, filed) = gguf_repositories_for(&[
        "text-generation",
        "text-to-speech",
        "image-text-to-text",
        "automatic-speech-recognition",
        "none",
        "text-to-image",
        "image-text-to-video",
        "feature-extraction",
        "any-to-any",
    ]);
    let hub = hub_filing(&content, &filed);

    let gguf: Vec<String> = catalog_of(&hub)
        .search("models/", Some(ModelFormat::Gguf), &first_page())
        .unwrap()
        .items
        .into_iter()
        .map(|model| model.repository.as_str().to_owned())
        .collect();

    assert_eq!(
        gguf,
        [
            "models/text-generation-0-GGUF",
            "models/image-text-to-text-2-GGUF",
            "models/none-4-GGUF",
        ]
    );
}

#[test]
fn a_page_short_of_the_repositories_left_out_is_filled_from_the_hub_s_next_pages() {
    let tasks: Vec<&str> = ["text-to-speech", "text-generation"].repeat(6);
    let (content, filed) = gguf_repositories_for(&tasks);
    let hub = hub_filing(&content, &filed).paging_models_by(3);
    let catalog = catalog_of(&hub);
    let page = |after: Option<PageCursor>| PageRequest {
        size: NonZeroUsize::new(4).unwrap(),
        after,
    };

    let first = catalog
        .search("models/", Some(ModelFormat::Gguf), &page(None))
        .unwrap();
    let second = catalog
        .search(
            "models/",
            Some(ModelFormat::Gguf),
            &page(first.next.clone()),
        )
        .unwrap();

    let ids = |models: &[RemoteModel]| -> Vec<String> {
        models
            .iter()
            .map(|model| model.repository.as_str().to_owned())
            .collect()
    };
    assert_eq!(
        ids(&first.items),
        [
            "models/text-generation-1-GGUF",
            "models/text-generation-3-GGUF",
            "models/text-generation-5-GGUF",
            "models/text-generation-7-GGUF",
        ]
    );
    assert_eq!(
        ids(&second.items),
        [
            "models/text-generation-9-GGUF",
            "models/text-generation-11-GGUF",
        ]
    );
    assert_eq!(second.next, None);
    assert!(
        hub.requests()
            .iter()
            .any(|request| request.parameter("cursor").is_some()),
        "the hub's next pages were not asked for"
    );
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

    assert_eq!(
        catalog.search("", None, &first_page()),
        Err(CatalogError::RateLimited {
            retry_after: Some(Duration::from_secs(7))
        })
    );
    assert_eq!(
        catalog.list_files(&repository_id()),
        Err(CatalogError::RateLimited {
            retry_after: Some(Duration::from_secs(7))
        })
    );
}
