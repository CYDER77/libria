//! What the token of the user's account opens, and where it goes: to the
//! hub, for the gated repositories only. Searches and every other
//! repository stay anonymous. Against a fake hub on this machine.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod support;

use std::io::{self, Write};
use std::num::NonZeroUsize;
use std::ops::ControlFlow;
use std::sync::{Arc, Mutex, PoisonError};

use libria_application::contract::model_catalog::CatalogContent;
use libria_application::contract::model_downloader::ServedFile;
use libria_application::fakes::gguf_chat_header;
use libria_application::ports::{
    CatalogAccounts, CatalogError, DownloadError, DownloadOutcome, ModelCatalog, ModelDownloader,
    PageRequest,
};
use libria_domain::{
    AccessRefusal, AccessToken, CatalogAccount, FileHeader, ModelFile, ModelFormat, ModelPackage,
    RemoteFile, RemotePackage, RepositoryId, Sha256,
};
use libria_gguf::test_support::GgufBytes;
use libria_hub::{HubAccounts, HubCatalog, HubClient, HubDownloader, HubOptions};
use support::FakeHub;
use tempfile::TempDir;

const GATED: &str = "meta-llama/Llama-3.2-1B-Instruct-GGUF";
const PUBLIC: &str = "bartowski/Llama-3.2-1B-Instruct-GGUF";
const TOKEN: &str = "hf_NicosSecret";

/// A small GGUF file of `repository`.
fn served(repository: &str) -> ServedFile {
    let content = GgufBytes::saying(&gguf_chat_header()).build_file();
    let sha256: String = {
        use sha2::Digest;
        sha2::Sha256::digest(&content)
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect()
    };
    ServedFile {
        file: RemoteFile {
            repository: RepositoryId::new(repository).unwrap(),
            file: ModelFile::new(
                "model-Q4_K_M.gguf",
                content.len() as u64,
                Sha256::from_hex(&sha256).unwrap(),
            )
            .unwrap(),
        },
        content,
        connection_drops_at: None,
    }
}

/// A hub with a gated repository and a public one, of one file each.
fn hub() -> FakeHub {
    FakeHub::start()
        .with_catalog(&CatalogContent::default())
        .serving(&[served(GATED), served(PUBLIC)])
        .gating(GATED)
}

/// The same, which accepts the user's token and let their account in.
fn open_hub() -> FakeHub {
    hub().accepting(TOKEN, "nico", &[GATED])
}

fn token(text: &str) -> AccessToken {
    AccessToken::new(text).unwrap()
}

/// A client that reaches `hub` with the token `text`.
fn client(hub: &FakeHub, text: &str) -> HubClient {
    let token = token(text);
    HubClient::new(&support::options(&hub.endpoint()))
        .unwrap()
        .with_token(move || Some(token.clone()))
}

/// What downloading the file of `repository` gives, and the folder it went
/// to.
fn download(
    client: HubClient,
    repository: &str,
) -> (Result<DownloadOutcome, DownloadError>, TempDir) {
    let folder = TempDir::new().unwrap();
    let mut downloader = HubDownloader::new(client, folder.path().join("models"));
    let outcome = downloader.download(&served(repository).file, &mut |_| ControlFlow::Continue(()));
    (outcome, folder)
}

fn first_page() -> PageRequest {
    PageRequest {
        size: NonZeroUsize::new(20).unwrap(),
        after: None,
    }
}

/// The model of `repository`, as a package.
fn package(repository: &str) -> RemotePackage {
    let file = served(repository).file;
    RemotePackage {
        repository: file.repository,
        package: ModelPackage::new(ModelFormat::Gguf, vec![file.file]).unwrap(),
    }
}

#[test]
fn a_token_whose_account_was_let_in_opens_a_gated_repository() {
    let hub = open_hub();
    let catalog = HubCatalog::new(client(&hub, TOKEN));
    let gated = served(GATED).file;

    assert_eq!(catalog.check_access(&gated.repository), Ok(()));
    assert_eq!(
        catalog.list_files(&gated.repository),
        Ok(vec![gated.file.clone()])
    );
    assert!(matches!(
        catalog.read_header(&gated),
        Ok(Some(FileHeader::Read(_)))
    ));
    assert!(catalog.conversation_memory(&package(GATED)).is_ok());
    let (outcome, _folder) = download(client(&hub, TOKEN), GATED);
    assert!(
        matches!(outcome, Ok(DownloadOutcome::Complete(_))),
        "{outcome:?}"
    );
}

#[test]
fn a_gated_repository_tells_why_it_stays_closed() {
    let cases = [
        (hub(), "hf_Unknown", AccessRefusal::TokenRefused),
        (
            hub().accepting(TOKEN, "nico", &[]),
            TOKEN,
            AccessRefusal::TermsNotAccepted,
        ),
        // Whatever terms the account accepted: the token cannot use it.
        (
            hub().accepting_fine_grained(TOKEN, "nico", &[GATED], false),
            TOKEN,
            AccessRefusal::TokenRefused,
        ),
    ];
    for (hub, text, refusal) in cases {
        let catalog = HubCatalog::new(client(&hub, text));
        let gated = served(GATED).file;

        assert_eq!(
            catalog.check_access(&gated.repository),
            Err(CatalogError::AccessRefused(refusal))
        );
        assert_eq!(
            catalog.read_header(&gated),
            Err(CatalogError::AccessRefused(refusal))
        );
        let (outcome, folder) = download(client(&hub, text), GATED);
        assert_eq!(outcome, Err(DownloadError::AccessRefused(refusal)));
        assert!(!folder.path().join("models").exists());
    }
}

#[test]
fn searches_and_public_repositories_never_carry_the_token() {
    let hub = open_hub();
    let catalog = HubCatalog::new(client(&hub, TOKEN));
    let public = served(PUBLIC).file;

    catalog.search("llama", None, &first_page()).unwrap();
    catalog.facts(&public.repository).unwrap();
    catalog.facts(&served(GATED).file.repository).unwrap();
    catalog.check_access(&public.repository).unwrap();
    catalog.list_files(&public.repository).unwrap();
    catalog.read_header(&public).unwrap();
    catalog.conversation_memory(&package(PUBLIC)).unwrap();
    download(client(&hub, TOKEN), PUBLIC).0.unwrap();

    assert!(hub.requests().len() >= 8);
    assert_eq!(hub.authorized(), []);
}

#[test]
fn a_public_repository_does_not_ask_for_the_token() {
    let hub = open_hub();
    let client = HubClient::new(&support::options(&hub.endpoint()))
        .unwrap()
        .with_token(|| panic!("the keychain was opened for nothing"));
    let catalog = HubCatalog::new(client.clone());

    catalog.search("", None, &first_page()).unwrap();
    catalog.list_files(&served(PUBLIC).file.repository).unwrap();
    download(client, PUBLIC).0.unwrap();
}

#[test]
fn the_token_goes_to_the_hub_and_not_where_it_sends_the_download() {
    let storage = FakeHub::start().serving(&[served(GATED)]);
    let hub = open_hub().sending_downloads_to(&storage.endpoint());

    let (outcome, _folder) = download(client(&hub, TOKEN), GATED);

    assert!(
        matches!(outcome, Ok(DownloadOutcome::Complete(_))),
        "{outcome:?}"
    );
    assert!(!storage.requests().is_empty());
    assert_eq!(storage.authorized(), []);
    let sent = hub.authorized();
    assert!(!sent.is_empty());
    assert!(
        sent.iter()
            .all(|(_, value)| *value == format!("Bearer {TOKEN}")),
        "{sent:?}"
    );
}

#[test]
fn the_hub_tells_whose_a_token_is() {
    let hub = hub()
        .accepting(TOKEN, "nico", &[])
        .accepting_fine_grained("hf_Gated", "zoe", &[], true)
        .accepting_fine_grained("hf_NotGated", "zoe", &[], false);
    let client = HubClient::new(&support::options(&hub.endpoint())).unwrap();
    let accounts = HubAccounts::new(client);
    let account = |name: &str, reads_gated| {
        Ok(Some(CatalogAccount {
            name: name.to_owned(),
            reads_gated,
        }))
    };

    assert_eq!(accounts.account_of(&token(TOKEN)), account("nico", true));
    assert_eq!(
        accounts.account_of(&token("hf_Gated")),
        account("zoe", true)
    );
    assert_eq!(
        accounts.account_of(&token("hf_NotGated")),
        account("zoe", false)
    );
    assert_eq!(accounts.account_of(&token("hf_Unknown")), Ok(None));
}

#[test]
fn the_user_makes_and_revokes_tokens_on_the_hub_s_own_pages() {
    let accounts = HubAccounts::new(HubClient::new(&HubOptions::default()).unwrap());

    assert_eq!(
        accounts.new_token_url(),
        "https://huggingface.co/settings/tokens/new?tokenType=read&displayName=LibrIA"
    );
    assert_eq!(
        accounts.tokens_url(),
        "https://huggingface.co/settings/tokens"
    );
}

#[test]
fn a_token_that_cannot_be_checked_is_not_called_refused() {
    let token = token(TOKEN);
    let of = |endpoint: &str| {
        let client = HubClient::new(&support::options(endpoint)).unwrap();
        HubAccounts::new(client).account_of(&token)
    };
    let busy = FakeHub::start().refusing_too_many_requests();

    assert_eq!(
        of(&FakeHub::unreachable_endpoint()),
        Err(CatalogError::Offline)
    );
    assert!(matches!(
        of(&busy.endpoint()),
        Err(CatalogError::RateLimited { .. })
    ));
}

/// A log kept in memory.
#[derive(Clone, Default)]
struct Log(Arc<Mutex<Vec<u8>>>);

impl Write for Log {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let mut log = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        log.extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[test]
fn the_token_stays_out_of_the_log_and_of_the_errors_at_their_most_talkative() {
    let log = Log::default();
    let written = log.clone();
    // For every thread: the requests run on the client's own.
    tracing_subscriber::fmt()
        .with_max_level(tracing::Level::TRACE)
        .with_writer(move || written.clone())
        .init();
    let open = open_hub();
    let closed = hub();

    for hub in [&open, &closed] {
        let client = client(hub, TOKEN);
        let account = HubAccounts::new(client.clone()).account_of(&token(TOKEN));
        let access = HubCatalog::new(client.clone()).check_access(&served(GATED).file.repository);
        let (outcome, _folder) = download(client, GATED);
        let told = format!("{account:?} {access:?} {outcome:?}");
        assert!(!told.contains("NicosSecret"), "{told}");
    }

    let log = log.0.lock().unwrap_or_else(PoisonError::into_inner);
    let log = String::from_utf8_lossy(&log);
    assert!(
        !log.is_empty(),
        "nothing was logged: the test proves nothing"
    );
    let leak = log.lines().find(|line| line.contains("NicosSecret"));
    assert_eq!(leak, None);
}
