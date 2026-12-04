//! LibrIA reaches the hub anonymously: it never sends the token of a
//! Hugging Face login the user made for other tools, which would tie
//! LibrIA's searches and downloads to their account.
//!
//! Alone in a test binary of its own, because it changes the process's
//! environment, which every test of a binary shares.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod support;

use std::num::NonZeroUsize;
use std::ops::ControlFlow;

use libria_application::contract::model_catalog::CatalogContent;
use libria_application::contract::model_downloader::ServedFile;
use libria_application::ports::{DownloadOutcome, ModelCatalog, ModelDownloader, PageRequest};
use libria_domain::{ModelFile, RemoteFile, RepositoryId, Sha256};
use libria_hub::{HubCatalog, HubClient, HubDownloader, PRIVATE_ENVIRONMENT};
use support::FakeHub;
use tempfile::TempDir;

/// A small file, and the SHA-256 of its content.
fn served() -> ServedFile {
    let content = b"GGUF and a few bytes".to_vec();
    let sha256: String = {
        use sha2::Digest;
        sha2::Sha256::digest(&content)
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect()
    };
    ServedFile {
        file: RemoteFile {
            repository: RepositoryId::new("someone/Model-GGUF").unwrap(),
            file: ModelFile::new(
                "model.gguf",
                content.len() as u64,
                Sha256::from_hex(&sha256).unwrap(),
            )
            .unwrap(),
        },
        content,
        connection_drops_at: None,
    }
}

#[test]
fn no_token_of_the_user_s_hugging_face_login_is_sent() {
    // The user logged in to Hugging Face with another tool. Setting the
    // environment is unsound only while another thread reads it; this is
    // the only test of its binary, and its first statement.
    #[allow(unsafe_code)]
    // SAFETY: no other thread of this process reads the environment now.
    unsafe {
        std::env::set_var("HF_TOKEN", "hf_the_user_s_own_token");
        for (name, value) in PRIVATE_ENVIRONMENT {
            std::env::set_var(name, value);
        }
    }
    let hub = FakeHub::start()
        .with_catalog(&CatalogContent {
            repositories: vec![],
        })
        .serving(&[served()]);
    let client = HubClient::new(&support::options(&hub.endpoint())).unwrap();
    let folder = TempDir::new().unwrap();
    let mut downloader = HubDownloader::new(client.clone(), folder.path().join("models"));

    let page = PageRequest {
        size: NonZeroUsize::new(20).unwrap(),
        after: None,
    };
    HubCatalog::new(client).search("", None, &page).unwrap();
    let outcome = downloader
        .download(&served().file, &mut |_| ControlFlow::Continue(()))
        .unwrap();

    assert!(
        matches!(outcome, DownloadOutcome::Complete(_)),
        "{outcome:?}"
    );
    let requests = hub.requests();
    assert!(requests.len() >= 2, "{requests:?}");
    let sent: Vec<_> = requests
        .iter()
        .filter_map(|request| request.authorization.as_deref())
        .collect();
    assert_eq!(sent, [] as [&str; 0]);
}
