//! Tests against the real Hugging Face hub, on one tiny public repository
//! of llama.cpp's maintainers: `ggml-org/tiny-llamas`, whose
//! `stories260K.gguf` weighs about 1 MB. They need the network, so they
//! are ignored by default: run them with `just test-hub`.
//!
//! They check what the fake hub of the other tests cannot: that the real
//! hub still answers the way this crate expects.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::num::NonZeroUsize;
use std::ops::ControlFlow;

use libria_application::ports::{
    DownloadError, DownloadOutcome, ModelCatalog, ModelDownloader, PageRequest,
};
use libria_domain::{ModelFile, RemoteFile, RepositoryId, Sha256};
use libria_hub::{HubCatalog, HubClient, HubDownloader, HubOptions};
use tempfile::TempDir;

const REPOSITORY: &str = "ggml-org/tiny-llamas";
const FILE: &str = "stories260K.gguf";
const FILE_SIZE: u64 = 1_185_376;
const FILE_SHA256: &str = "047bf46455a544931cff6fef14d7910154c56afbc23ab1c5e56a72e69912c04b";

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
    let page = PageRequest {
        size: NonZeroUsize::new(20).unwrap(),
        after: None,
    };

    let found = catalog.search(REPOSITORY, &page).unwrap();

    let model = found
        .items
        .iter()
        .find(|model| model.repository == repository())
        .expect("the repository is not among the results");
    assert!(!model.gated);
}

#[test]
#[ignore = "needs the network: run with `just test-hub`"]
fn the_files_come_with_the_size_and_sha256_the_hub_publishes() {
    let catalog = HubCatalog::new(client());

    let files = catalog.list_files(&repository()).unwrap();

    assert!(files.contains(&remote_file(FILE).file), "{files:?}");
    assert!(files.iter().all(|file| file.name().ends_with(".gguf")));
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
        .download(&file, &mut |progress| {
            if progress.downloaded_bytes() == 0 {
                ControlFlow::Continue(())
            } else {
                ControlFlow::Break(())
            }
        })
        .unwrap();
    assert_eq!(cancelled, DownloadOutcome::Cancelled);
    let kept = downloader.partial_size(&file).unwrap();
    assert!(kept > 0);

    let mut least_reported = u64::MAX;
    let result = downloader.download(&file, &mut |progress| {
        least_reported = least_reported.min(progress.downloaded_bytes());
        ControlFlow::Continue(())
    });

    let Ok(DownloadOutcome::Complete(downloaded)) = result else {
        panic!("expected a complete download, got {result:?}");
    };
    assert!(least_reported >= kept, "{least_reported} < {kept}");
    assert_eq!(downloaded.sha256.as_hex(), FILE_SHA256);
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
