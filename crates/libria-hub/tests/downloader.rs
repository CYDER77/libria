//! What the Hugging Face downloader does beyond the `ModelDownloader`
//! contract: where it writes, what it asks the hub, what it refuses, and
//! how the hub's failures reach the application. Against a fake hub on
//! this machine.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod support;

use std::fs::{self, File};
use std::io::Write;
use std::ops::ControlFlow;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use libria_application::ApplicationError;
use libria_application::downloads::{DownloadQueue, DownloadState};
use libria_application::fakes::{
    FakeClock, FakeEngineDescription, FakeModelLibrary, FakeSystemMemory, gguf_abilities,
    gguf_chat_header,
};
use libria_application::ports::{
    DownloadError, DownloadListener, DownloadOutcome, DownloadedFile, ModelDownloader,
};
use libria_application::use_cases::{FileJudge, finish_download, request_download, run_download};
use libria_domain::{
    AccessRefusal, DownloadProgress, FileHeader, GitBlobSha1, HeaderFacts, ModelFile, ModelFormat,
    ModelPackage, Reason, RemoteFile, RemotePackage, RepositoryId, Sha256, Timestamp,
};
use libria_gguf::test_support::GgufBytes;
use libria_hub::{HubClient, HubDownloader, HubOptions};
use support::FakeHub;
use tempfile::TempDir;

use libria_application::contract::model_downloader::ServedFile;

/// 100 KiB of bytes, and their SHA-256.
fn content() -> Vec<u8> {
    (0..100 * 1024).map(|i: u32| (i % 241) as u8).collect()
}

const CONTENT_SHA256: &str = "580b8b2b7e56ce325d8f1cd7666e56b0f36da4768b61205daca9bf883225096c";

/// A file of the content above, in a folder of its repository.
fn served() -> ServedFile {
    let content = content();
    ServedFile {
        file: remote_file(
            "bartowski/Llama-3.2-1B-Instruct-GGUF",
            "Q4_K_M/Llama-3.2-1B-Instruct-Q4_K_M.gguf",
            content.len() as u64,
            &sha256_of(&content),
        ),
        content,
        connection_drops_at: None,
    }
}

fn sha256_of(content: &[u8]) -> String {
    use sha2::Digest;
    sha2::Sha256::digest(content)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn remote_file(repository: &str, name: &str, size: u64, sha256: &str) -> RemoteFile {
    RemoteFile {
        repository: RepositoryId::new(repository).unwrap(),
        file: ModelFile::new(name, size, Sha256::from_hex(sha256).unwrap()).unwrap(),
    }
}

/// A downloader of `hub`'s files, writing under its own models folder.
struct Setup {
    downloader: HubDownloader,
    folder: TempDir,
}

impl Setup {
    fn new(options: &HubOptions) -> Self {
        let folder = TempDir::new().unwrap();
        let downloader = HubDownloader::new(
            HubClient::new(options).unwrap(),
            folder.path().join("models"),
        );
        Self { downloader, folder }
    }

    fn of(hub: &FakeHub) -> Self {
        Self::new(&support::options(&hub.endpoint()))
    }

    fn models(&self) -> PathBuf {
        self.folder.path().join("models")
    }

    /// Where the served file is written once complete.
    fn final_path(&self) -> PathBuf {
        self.models()
            .join("bartowski")
            .join("Llama-3.2-1B-Instruct-GGUF")
            .join("Q4_K_M")
            .join("Llama-3.2-1B-Instruct-Q4_K_M.gguf")
    }

    /// Where the served file is kept while partial.
    fn partial_path(&self) -> PathBuf {
        self.final_path()
            .with_file_name("Llama-3.2-1B-Instruct-Q4_K_M.gguf.part")
    }

    /// Where the checksum of the served file's partial bytes is saved.
    fn state_path(&self) -> PathBuf {
        self.final_path()
            .with_file_name("Llama-3.2-1B-Instruct-Q4_K_M.gguf.part.state")
    }

    /// Downloads from `hub` from now on, into the same folder.
    fn reach(&mut self, hub: &FakeHub) {
        self.reach_with(&support::options(&hub.endpoint()));
    }

    fn reach_with(&mut self, options: &HubOptions) {
        self.downloader = HubDownloader::new(HubClient::new(options).unwrap(), self.models());
    }

    fn download(&mut self, file: &RemoteFile) -> Result<DownloadOutcome, DownloadError> {
        self.downloader
            .download(file, &mut |_: DownloadProgress| ControlFlow::Continue(()))
    }

    /// Downloads `file` and cancels at the first progress that shows bytes
    /// downloaded; gives the bytes kept.
    fn download_and_cancel(&mut self, file: &RemoteFile) -> u64 {
        let mut kept = 0;
        let result = self
            .downloader
            .download(file, &mut |progress: DownloadProgress| {
                kept = progress.downloaded_bytes();
                if kept == 0 {
                    return ControlFlow::Continue(());
                }
                ControlFlow::Break(())
            });
        assert_eq!(result, Ok(DownloadOutcome::Cancelled));
        kept
    }
}

fn complete(result: Result<DownloadOutcome, DownloadError>) -> DownloadedFile {
    match result {
        Ok(DownloadOutcome::Complete(downloaded)) => downloaded,
        other => panic!("expected a complete download, got {other:?}"),
    }
}

#[test]
fn the_sha256_of_the_test_content_is_right() {
    assert_eq!(sha256_of(&content()), CONTENT_SHA256);
}

#[test]
fn a_file_is_written_in_the_models_folder_under_its_repository_and_path() {
    let hub = FakeHub::start().serving(&[served()]);
    let mut setup = Setup::of(&hub);

    let downloaded = complete(setup.download(&served().file));

    assert_eq!(downloaded.path, setup.final_path());
    assert_eq!(fs::read(setup.final_path()).unwrap(), content());
    assert!(!setup.partial_path().exists());
}

#[test]
fn a_partial_file_is_kept_next_to_the_file_with_a_part_extension() {
    let hub = FakeHub::start().serving(&[served()]);
    let mut setup = Setup::of(&hub);

    let kept = setup.download_and_cancel(&served().file);

    assert_eq!(
        fs::read(setup.partial_path()).unwrap(),
        content()[..kept as usize]
    );
    assert!(!setup.final_path().exists());
}

#[test]
fn a_resumed_download_asks_the_hub_only_for_the_missing_bytes() {
    let hub = FakeHub::start().serving(&[served()]);
    let mut setup = Setup::of(&hub);
    let kept = setup.download_and_cancel(&served().file);

    complete(setup.download(&served().file));

    let last_get = hub
        .requests()
        .into_iter()
        .rfind(|request| request.method == "GET")
        .unwrap();
    let last_byte = content().len() - 1;
    assert_eq!(last_get.range, Some(format!("bytes={kept}-{last_byte}")));
    assert_eq!(fs::read(setup.final_path()).unwrap(), content());
}

#[test]
fn a_hub_sending_the_whole_file_despite_the_range_starts_it_again() {
    let hub = FakeHub::start().serving(&[served()]).ignoring_ranges();
    let mut setup = Setup::of(&hub);
    setup.download_and_cancel(&served().file);

    let downloaded = complete(setup.download(&served().file));

    assert_eq!(&downloaded.checksum, served().file.file.checksum());
    assert_eq!(fs::read(setup.final_path()).unwrap(), content());
}

#[test]
fn a_partial_file_longer_than_the_file_is_started_again() {
    let hub = FakeHub::start().serving(&[served()]);
    let mut setup = Setup::of(&hub);
    fs::create_dir_all(setup.partial_path().parent().unwrap()).unwrap();
    fs::write(setup.partial_path(), vec![0; content().len() + 10]).unwrap();

    let downloaded = complete(setup.download(&served().file));

    assert_eq!(&downloaded.checksum, served().file.file.checksum());
    assert_eq!(fs::read(setup.final_path()).unwrap(), content());
}

#[test]
fn a_partial_file_with_every_byte_is_finished_without_downloading() {
    let hub = FakeHub::start().serving(&[served()]);
    let mut setup = Setup::of(&hub);
    fs::create_dir_all(setup.partial_path().parent().unwrap()).unwrap();
    fs::write(setup.partial_path(), content()).unwrap();

    let downloaded = complete(setup.download(&served().file));

    assert_eq!(&downloaded.checksum, served().file.file.checksum());
    assert!(hub.requests().iter().all(|request| request.method != "GET"));
}

#[test]
fn a_file_left_complete_is_checked_without_asking_the_hub() {
    let hub = FakeHub::start().serving(&[served()]);
    let mut setup = Setup::of(&hub);
    complete(setup.download(&served().file));
    let asked = hub.requests().len();

    let downloaded = complete(setup.download(&served().file));

    assert_eq!(&downloaded.checksum, served().file.file.checksum());
    assert_eq!(hub.requests().len(), asked);
}

#[test]
fn a_file_of_another_size_under_the_file_s_name_is_downloaded_again() {
    let hub = FakeHub::start().serving(&[served()]);
    let mut setup = Setup::of(&hub);
    fs::create_dir_all(setup.final_path().parent().unwrap()).unwrap();
    fs::write(setup.final_path(), b"not the model").unwrap();

    let downloaded = complete(setup.download(&served().file));

    assert_eq!(&downloaded.checksum, served().file.file.checksum());
    assert_eq!(fs::read(setup.final_path()).unwrap(), content());
}

#[test]
fn discarding_a_complete_file_deletes_it() {
    let hub = FakeHub::start().serving(&[served()]);
    let mut setup = Setup::of(&hub);
    complete(setup.download(&served().file));

    setup.downloader.discard(&served().file).unwrap();

    assert!(!setup.final_path().exists());
}

#[test]
fn a_file_of_a_gated_repository_is_refused_for_want_of_a_token_and_nothing_is_written() {
    let served = served();
    let hub = FakeHub::start()
        .serving(std::slice::from_ref(&served))
        .gating(served.file.repository.as_str());
    let mut setup = Setup::of(&hub);

    assert_eq!(
        setup.download(&served.file),
        Err(DownloadError::AccessRefused(AccessRefusal::NoToken))
    );
    assert_eq!(setup.downloader.bytes_on_disk(&served.file), Ok(0));
}

#[test]
fn a_file_the_hub_does_not_have_is_not_found() {
    let hub = FakeHub::start().serving(&[served()]);
    let mut setup = Setup::of(&hub);
    let missing_file = remote_file(
        "bartowski/Llama-3.2-1B-Instruct-GGUF",
        "Llama-3.2-1B-Instruct-Q8_0.gguf",
        10,
        CONTENT_SHA256,
    );
    let missing_repository = remote_file("nobody/Nothing-GGUF", "model.gguf", 10, CONTENT_SHA256);

    assert_eq!(setup.download(&missing_file), Err(DownloadError::NotFound));
    assert_eq!(
        setup.download(&missing_repository),
        Err(DownloadError::NotFound)
    );
}

#[test]
fn an_unreachable_hub_is_offline() {
    let mut setup = Setup::new(&support::options(&FakeHub::unreachable_endpoint()));

    assert_eq!(setup.download(&served().file), Err(DownloadError::Offline));
}

#[test]
fn a_hub_that_does_not_answer_in_time_has_timed_out() {
    let hub = FakeHub::start().serving(&[served()]).silent();
    let mut setup = Setup::new(&HubOptions {
        read_timeout: Duration::from_millis(300),
        ..support::options(&hub.endpoint())
    });

    assert_eq!(setup.download(&served().file), Err(DownloadError::TimedOut));
}

/// A downloader of `hub`'s files that waits for the hub much longer than
/// the tests last: only a stop can end its wait in time.
fn patient_setup(hub: &FakeHub) -> Setup {
    Setup::new(&HubOptions {
        read_timeout: Duration::from_secs(30),
        ..support::options(&hub.endpoint())
    })
}

/// Downloads `file` and asks to stop `after` the start, as a pause does;
/// gives the outcome and how long the download took to end once asked.
fn stop_after(
    setup: &mut Setup,
    file: &RemoteFile,
    after: Duration,
) -> (Result<DownloadOutcome, DownloadError>, Duration) {
    let asked = Instant::now() + after;
    let outcome = setup.downloader.download(file, &mut |_| {
        if Instant::now() >= asked {
            ControlFlow::Break(())
        } else {
            ControlFlow::Continue(())
        }
    });
    (outcome, Instant::now().saturating_duration_since(asked))
}

#[test]
fn a_download_stalled_by_the_hub_still_stops_when_asked() {
    let hub = FakeHub::start().serving(&[served()]).stalling_at(32 * 1024);
    let mut setup = patient_setup(&hub);

    let (outcome, ended_in) = stop_after(&mut setup, &served().file, Duration::from_millis(300));

    assert_eq!(outcome, Ok(DownloadOutcome::Cancelled));
    assert!(
        ended_in < Duration::from_secs(1),
        "ended {ended_in:?} after"
    );
    assert_eq!(
        setup.downloader.bytes_on_disk(&served().file),
        Ok(32 * 1024)
    );
}

#[test]
fn a_download_the_hub_has_not_answered_yet_still_stops_when_asked() {
    let hub = FakeHub::start().serving(&[served()]).silent();
    let mut setup = patient_setup(&hub);

    let (outcome, ended_in) = stop_after(&mut setup, &served().file, Duration::from_millis(300));

    assert_eq!(outcome, Ok(DownloadOutcome::Cancelled));
    assert!(
        ended_in < Duration::from_secs(1),
        "ended {ended_in:?} after"
    );
}

/// A file of 3 MiB, in the same folder as [`served`]: reading back 2 MiB
/// of it takes more than one piece.
fn large_served() -> ServedFile {
    let content: Vec<u8> = (0..3 * 1024 * 1024).map(|i: u32| (i % 251) as u8).collect();
    ServedFile {
        file: remote_file(
            "bartowski/Llama-3.2-1B-Instruct-GGUF",
            "Q4_K_M/large.gguf",
            content.len() as u64,
            &sha256_of(&content),
        ),
        content,
        connection_drops_at: None,
    }
}

#[test]
fn a_resume_stops_when_asked_while_it_reads_back_what_was_kept() {
    let large = large_served();
    let hub = FakeHub::start().serving(std::slice::from_ref(&large));
    let mut setup = Setup::of(&hub);
    let partial = setup.partial_path().with_file_name("large.gguf.part");
    fs::create_dir_all(partial.parent().unwrap()).unwrap();
    fs::write(&partial, &large.content[..2 * 1024 * 1024]).unwrap();

    let outcome = setup
        .downloader
        .download(&large.file, &mut |_| ControlFlow::Break(()));

    assert_eq!(outcome, Ok(DownloadOutcome::Cancelled));
    assert_eq!(hub.requests(), []);
    assert_eq!(fs::metadata(&partial).unwrap().len(), 2 * 1024 * 1024);
}

/// Where [`stop_at_the_stall`] stops: three pieces of the file in.
const STALL_AT: u64 = 48 * 1024;

/// Downloads `served` into `setup`'s folder from a hub that stops sending
/// it at [`STALL_AT`], and stops there, as a pause does.
fn stop_at_the_stall(setup: &mut Setup, served: &ServedFile) {
    let hub = FakeHub::start()
        .serving(std::slice::from_ref(served))
        .stalling_at(STALL_AT);
    setup.reach_with(&HubOptions {
        read_timeout: Duration::from_secs(30),
        ..support::options(&hub.endpoint())
    });
    let (outcome, _) = stop_after(setup, &served.file, Duration::from_millis(300));
    assert_eq!(outcome, Ok(DownloadOutcome::Cancelled));
}

/// Downloads the served file to its end from a hub that does not stall.
fn resume(setup: &mut Setup) -> DownloadedFile {
    let hub = FakeHub::start().serving(&[served()]);
    setup.reach(&hub);
    complete(setup.download(&served().file))
}

#[test]
fn a_stopped_download_resumes_without_reading_back_what_it_kept() {
    use std::os::unix::fs::PermissionsExt;
    let mut setup = Setup::new(&HubOptions::default());
    stop_at_the_stall(&mut setup, &served());
    let partial = setup.partial_path();
    assert_eq!(fs::metadata(&partial).unwrap().len(), STALL_AT);
    // Write-only: reading the kept bytes back would fail.
    fs::set_permissions(&partial, fs::Permissions::from_mode(0o200)).unwrap();

    let downloaded = resume(&mut setup);

    assert_eq!(downloaded.checksum.as_hex(), CONTENT_SHA256);
}

#[test]
fn bytes_kept_beyond_the_saved_checksum_are_read_back() {
    // As when the app is killed between two saves of the checksum.
    let mut setup = Setup::new(&HubOptions::default());
    stop_at_the_stall(&mut setup, &served());
    let more = &content()[STALL_AT as usize..STALL_AT as usize + 16 * 1024];
    let mut partial = File::options()
        .append(true)
        .open(setup.partial_path())
        .unwrap();
    partial.write_all(more).unwrap();
    drop(partial);

    let downloaded = resume(&mut setup);

    assert_eq!(downloaded.checksum.as_hex(), CONTENT_SHA256);
}

#[test]
fn a_saved_checksum_of_more_bytes_than_kept_is_ignored() {
    let mut setup = Setup::new(&HubOptions::default());
    stop_at_the_stall(&mut setup, &served());
    File::options()
        .write(true)
        .open(setup.partial_path())
        .unwrap()
        .set_len(16 * 1024)
        .unwrap();

    let downloaded = resume(&mut setup);

    assert_eq!(downloaded.checksum.as_hex(), CONTENT_SHA256);
}

#[test]
fn a_damaged_saved_checksum_is_ignored() {
    let mut setup = Setup::new(&HubOptions::default());
    stop_at_the_stall(&mut setup, &served());
    fs::write(setup.state_path(), b"damaged").unwrap();

    let downloaded = resume(&mut setup);

    assert_eq!(downloaded.checksum.as_hex(), CONTENT_SHA256);
}

#[test]
fn a_saved_checksum_that_does_not_match_the_kept_bytes_does_not_cost_the_download() {
    // The checksum of the same number of bytes of another file.
    let mut other = served();
    other.content.reverse();
    other.file = remote_file(
        "bartowski/Llama-3.2-1B-Instruct-GGUF",
        "Q4_K_M/other.gguf",
        other.content.len() as u64,
        &sha256_of(&other.content),
    );
    let mut setup = Setup::new(&HubOptions::default());
    stop_at_the_stall(&mut setup, &served());
    stop_at_the_stall(&mut setup, &other);
    let other_state = setup.state_path().with_file_name("other.gguf.part.state");
    fs::copy(other_state, setup.state_path()).unwrap();

    let downloaded = resume(&mut setup);

    assert_eq!(downloaded.checksum.as_hex(), CONTENT_SHA256);
}

#[test]
fn a_finished_download_leaves_no_saved_checksum() {
    let mut setup = Setup::new(&HubOptions::default());
    stop_at_the_stall(&mut setup, &served());

    resume(&mut setup);

    assert!(!setup.state_path().exists());
}

#[test]
fn discarding_a_download_deletes_its_saved_checksum() {
    let mut setup = Setup::new(&HubOptions::default());
    stop_at_the_stall(&mut setup, &served());

    setup.downloader.discard(&served().file).unwrap();

    assert!(!setup.partial_path().exists());
    assert!(!setup.state_path().exists());
}

#[test]
fn a_hub_refusing_too_many_requests_is_rate_limited() {
    let hub = FakeHub::start()
        .serving(&[served()])
        .refusing_too_many_requests();
    let mut setup = Setup::of(&hub);

    assert_eq!(
        setup.download(&served().file),
        Err(DownloadError::RateLimited {
            retry_after: Some(Duration::from_secs(7))
        })
    );
}

/// A downloader whose models folder sits two folders deep in a temporary
/// folder, so that the paths below, which would lead out of the models
/// folder, all lead to the same file of the temporary folder: `victim`.
struct Escape {
    downloader: HubDownloader,
    folder: TempDir,
}

impl Escape {
    fn of(hub: &FakeHub) -> Self {
        let folder = TempDir::new().unwrap();
        let models = folder.path().join("a").join("b").join("models");
        let client = HubClient::new(&support::options(&hub.endpoint())).unwrap();
        Self {
            downloader: HubDownloader::new(client, models),
            folder,
        }
    }

    /// The file every escaping path below leads to.
    fn victim(&self) -> PathBuf {
        self.folder.path().join("a").join("escape.gguf")
    }

    /// Files whose repository or name, from the network, would lead from
    /// the models folder to [`Self::victim`].
    fn escaping_files(&self) -> Vec<RemoteFile> {
        let absolute = self.victim().to_str().unwrap().to_owned();
        [
            ("../..", "escape.gguf"),
            ("someone/Model-GGUF", "../../../../escape.gguf"),
            ("someone/Model-GGUF", absolute.as_str()),
        ]
        .into_iter()
        .map(|(repository, name)| remote_file(repository, name, 10, CONTENT_SHA256))
        .collect()
    }

    /// Every file under the temporary folder.
    fn files(&self) -> Vec<PathBuf> {
        fn walk(folder: &Path, found: &mut Vec<PathBuf>) {
            for entry in fs::read_dir(folder).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    walk(&path, found);
                } else {
                    found.push(path);
                }
            }
        }
        let mut found = Vec::new();
        walk(self.folder.path(), &mut found);
        found
    }
}

#[test]
fn a_file_name_that_would_leave_the_models_folder_is_refused_before_asking_the_hub() {
    let hub = FakeHub::start().serving(&[served()]);
    let mut escape = Escape::of(&hub);

    for file in escape.escaping_files() {
        let result = escape
            .downloader
            .download(&file, &mut |_| ControlFlow::Continue(()));

        assert!(
            matches!(result, Err(DownloadError::Storage(_))),
            "{}: {result:?}",
            file.file.name()
        );
    }
    assert_eq!(hub.requests(), []);
    assert_eq!(escape.files(), Vec::<PathBuf>::new());
}

#[test]
fn a_file_name_that_would_leave_the_models_folder_deletes_nothing() {
    let hub = FakeHub::start().serving(&[served()]);
    let mut escape = Escape::of(&hub);
    let victim = escape.victim();
    fs::create_dir_all(victim.parent().unwrap()).unwrap();
    fs::write(&victim, b"theirs").unwrap();
    fs::write(victim.with_extension("gguf.part"), b"theirs too").unwrap();

    for file in escape.escaping_files() {
        let result = escape.downloader.discard(&file);

        assert!(
            matches!(result, Err(DownloadError::Storage(_))),
            "{}: {result:?}",
            file.file.name()
        );
    }
    assert_eq!(fs::read(&victim).unwrap(), b"theirs");
    assert_eq!(
        fs::read(victim.with_extension("gguf.part")).unwrap(),
        b"theirs too"
    );
}

const DAY: Duration = Duration::from_secs(24 * 60 * 60);

/// Writes a file of a few bytes at `path`, its folders made as needed, last
/// written `age` ago.
fn write_aged(path: &Path, age: Duration) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, b"some bytes").unwrap();
    File::options()
        .write(true)
        .open(path)
        .unwrap()
        .set_modified(SystemTime::now() - age)
        .unwrap();
}

/// The moment `age` ago.
fn ago(age: Duration) -> Timestamp {
    let since_epoch = (SystemTime::now() - age)
        .duration_since(UNIX_EPOCH)
        .unwrap();
    Timestamp::from_unix_millis(i64::try_from(since_epoch.as_millis()).unwrap())
}

#[test]
fn partial_files_last_written_before_the_cutoff_are_deleted_at_any_depth() {
    let mut setup = Setup::new(&HubOptions::default());
    let models = setup.models();
    let old = models.join("owner/name/old.gguf.part");
    let deep = models.join("owner/name/Q4_K_M/deep.gguf.part");
    let recent = models.join("owner/name/recent.gguf.part");
    write_aged(&old, 4 * DAY);
    write_aged(&deep, 4 * DAY);
    write_aged(&recent, DAY);

    let mut discarded = setup
        .downloader
        .discard_partials_written_before(ago(3 * DAY))
        .unwrap();

    discarded.sort();
    assert_eq!(discarded, [deep.clone(), old.clone()]);
    assert!(!old.exists());
    assert!(!deep.exists());
    assert!(recent.exists());
}

#[test]
fn an_abandoned_partial_file_goes_with_its_saved_checksum() {
    let mut setup = Setup::new(&HubOptions::default());
    stop_at_the_stall(&mut setup, &served());
    for path in [setup.partial_path(), setup.state_path()] {
        File::options()
            .write(true)
            .open(path)
            .unwrap()
            .set_modified(SystemTime::now() - 4 * DAY)
            .unwrap();
    }

    let discarded = setup
        .downloader
        .discard_partials_written_before(ago(3 * DAY))
        .unwrap();

    assert_eq!(discarded, [setup.partial_path()]);
    assert!(!setup.state_path().exists());
}

#[test]
fn a_saved_checksum_left_without_its_partial_file_goes_once_abandoned() {
    let mut setup = Setup::new(&HubOptions::default());
    let models = setup.models();
    let old = models.join("owner/name/old.gguf.part.state");
    let recent = models.join("owner/name/recent.gguf.part.state");
    write_aged(&old, 4 * DAY);
    write_aged(&recent, DAY);

    let discarded = setup
        .downloader
        .discard_partials_written_before(ago(3 * DAY))
        .unwrap();

    assert_eq!(discarded, [] as [PathBuf; 0]);
    assert!(!old.exists());
    assert!(recent.exists());
}

#[test]
fn complete_files_and_other_files_are_never_deleted_however_old() {
    let mut setup = Setup::new(&HubOptions::default());
    let models = setup.models();
    let complete = models.join("owner/name/model.gguf");
    let notes = models.join("owner/name/notes.txt");
    let folder = models.join("owner/name/folder.part");
    write_aged(&complete, 30 * DAY);
    write_aged(&notes, 30 * DAY);
    fs::create_dir_all(&folder).unwrap();

    let discarded = setup
        .downloader
        .discard_partials_written_before(ago(Duration::ZERO));

    assert_eq!(discarded, Ok(vec![]));
    assert!(complete.exists());
    assert!(notes.exists());
    assert!(folder.is_dir());
}

#[cfg(unix)]
#[test]
fn links_are_not_followed_out_of_the_models_folder() {
    let mut setup = Setup::new(&HubOptions::default());
    let outside = setup.folder.path().join("outside");
    let target = outside.join("theirs.gguf.part");
    write_aged(&target, 30 * DAY);
    fs::create_dir_all(setup.models()).unwrap();
    std::os::unix::fs::symlink(&outside, setup.models().join("link")).unwrap();
    std::os::unix::fs::symlink(&target, setup.models().join("link.gguf.part")).unwrap();

    let discarded = setup
        .downloader
        .discard_partials_written_before(ago(Duration::ZERO));

    assert_eq!(discarded, Ok(vec![]));
    assert!(target.exists());
}

/// A file of the content above kept in Git, with its blob id as `git
/// hash-object` gives it.
fn served_from_git() -> ServedFile {
    let content = content();
    let blob = {
        use sha1::Digest;
        let mut hasher = sha1::Sha1::new();
        hasher.update(format!("blob {}\0", content.len()).as_bytes());
        hasher.update(&content);
        hasher
            .finalize()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>()
    };
    ServedFile {
        file: RemoteFile {
            repository: RepositoryId::new("Qwen/Qwen2.5-0.5B-Instruct").unwrap(),
            file: ModelFile::new(
                "tokenizer.json",
                content.len() as u64,
                GitBlobSha1::from_hex(&blob).unwrap(),
            )
            .unwrap(),
        },
        content,
        connection_drops_at: None,
    }
}

#[test]
fn a_file_kept_in_git_stopped_midway_resumes_by_reading_back_its_bytes() {
    let served = served_from_git();
    let mut setup = Setup::new(&HubOptions::default());
    stop_at_the_stall(&mut setup, &served);
    let partial = setup
        .models()
        .join("Qwen/Qwen2.5-0.5B-Instruct/tokenizer.json.part");
    assert_eq!(fs::metadata(&partial).unwrap().len(), STALL_AT);
    // No checksum is saved for a file kept in Git: it is small.
    assert!(!partial.with_extension("part.state").exists());

    let hub = FakeHub::start().serving(std::slice::from_ref(&served));
    setup.reach(&hub);
    let downloaded = complete(setup.download(&served.file));

    assert_eq!(&downloaded.checksum, served.file.file.checksum());
    assert_eq!(fs::read(&downloaded.path).unwrap(), content());
}

/// A chat model's GGUF file of a few hundred kibibytes, whose weights hold
/// `tensor_type`.
fn served_model(tensor_type: u32) -> ServedFile {
    let mut content = GgufBytes::saying(&HeaderFacts {
        tensor_types: vec![tensor_type],
        ..gguf_chat_header()
    })
    // Longer than the first piece of the file the hub sends.
    .text("tokenizer.ggml.vocabulary", &"x".repeat(40 * 1024))
    .build();
    content.resize(600 * 1024, 0);
    ServedFile {
        file: remote_file(
            "bartowski/Llama-3.2-1B-Instruct-GGUF",
            "Q4_K_M/Llama-3.2-1B-Instruct-Q4_K_M.gguf",
            content.len() as u64,
            &sha256_of(&content),
        ),
        content,
        connection_drops_at: None,
    }
}

/// Notes the header it hears, and stops the download there when told to.
#[derive(Default)]
struct HeaderListener {
    headers: Vec<FileHeader>,
    stops: bool,
}

impl DownloadListener for HeaderListener {
    fn on_progress(&mut self, _: DownloadProgress) -> ControlFlow<()> {
        ControlFlow::Continue(())
    }

    fn on_header(&mut self, header: &FileHeader) -> ControlFlow<()> {
        self.headers.push(header.clone());
        if self.stops {
            ControlFlow::Break(())
        } else {
            ControlFlow::Continue(())
        }
    }
}

#[test]
fn a_download_whose_header_shows_an_unknown_tensor_type_stops_and_leaves_nothing() {
    let served = served_model(145);
    let hub = FakeHub::start().serving(std::slice::from_ref(&served));
    let mut setup = Setup::of(&hub);
    let package = RemotePackage {
        repository: served.file.repository.clone(),
        package: ModelPackage::new(ModelFormat::Gguf, vec![served.file.file.clone()]).unwrap(),
    };
    let mut library = FakeModelLibrary::default();
    let mut queue = DownloadQueue::new();
    request_download(&mut queue, &setup.downloader, package, None);
    let job = queue.start_next().unwrap();
    let judge = FileJudge {
        engine: &FakeEngineDescription::new(gguf_abilities()),
        memory: &FakeSystemMemory::unknown(),
    };
    let mut most = 0;

    let finished = run_download(&mut setup.downloader, &judge, job, &mut |progress| {
        most = most.max(progress.downloaded_bytes());
    });
    let added = finish_download(
        &mut queue,
        &mut setup.downloader,
        &mut library,
        &FakeClock::at(Timestamp::from_unix_millis(0)),
        finished,
    );

    assert_eq!(added, Ok(None));
    assert_eq!(
        queue.downloads().next().unwrap().state(),
        &DownloadState::Failed(ApplicationError::Unusable(Reason::UnknownTensorType(
            "145".to_owned()
        )))
    );
    assert!(most < served.content.len() as u64 / 2, "{most} bytes");
    assert!(!setup.final_path().exists());
    assert!(!setup.partial_path().exists());
    assert!(!setup.state_path().exists());
    let asked = hub.requests();
    let transfers = asked.iter().filter(|request| request.method == "GET");
    assert_eq!(transfers.count(), 1, "{asked:?}");
}

#[test]
fn a_model_whose_header_proves_nothing_against_it_arrives_whole() {
    let served = served_model(12);
    let hub = FakeHub::start().serving(std::slice::from_ref(&served));
    let mut setup = Setup::of(&hub);
    let mut listener = HeaderListener::default();

    let downloaded = complete(setup.downloader.download(&served.file, &mut listener));

    assert_eq!(fs::read(downloaded.path).unwrap(), served.content);
    let [FileHeader::Read(header)] = listener.headers.as_slice() else {
        panic!("expected one whole header, got {:?}", listener.headers);
    };
    assert!(header.tensor_types.contains(&12));
}

#[test]
fn the_header_of_a_partial_file_is_read_before_asking_the_hub() {
    let served = served_model(145);
    let hub = FakeHub::start().serving(std::slice::from_ref(&served));
    let mut setup = Setup::of(&hub);
    // Left by a version that did not look at it.
    fs::create_dir_all(setup.partial_path().parent().unwrap()).unwrap();
    fs::write(setup.partial_path(), &served.content[..300 * 1024]).unwrap();
    let mut listener = HeaderListener {
        stops: true,
        ..HeaderListener::default()
    };

    let outcome = setup.downloader.download(&served.file, &mut listener);

    assert_eq!(outcome, Ok(DownloadOutcome::Cancelled));
    assert_eq!(listener.headers.len(), 1);
    assert_eq!(hub.requests(), []);
}

#[test]
fn a_header_only_partly_on_disk_is_told_once_the_rest_arrives() {
    let served = served_model(145);
    let hub = FakeHub::start().serving(std::slice::from_ref(&served));
    let mut setup = Setup::of(&hub);
    fs::create_dir_all(setup.partial_path().parent().unwrap()).unwrap();
    fs::write(setup.partial_path(), &served.content[..10 * 1024]).unwrap();
    let mut listener = HeaderListener::default();

    complete(setup.downloader.download(&served.file, &mut listener));

    assert!(matches!(listener.headers.as_slice(), [FileHeader::Read(_)]));
}

#[test]
fn a_file_that_ends_before_its_header_does_is_damaged() {
    let mut served = served_model(12);
    served.content.truncate(20 * 1024);
    served.file = remote_file(
        "bartowski/Llama-3.2-1B-Instruct-GGUF",
        "Q4_K_M/Llama-3.2-1B-Instruct-Q4_K_M.gguf",
        served.content.len() as u64,
        &sha256_of(&served.content),
    );
    let hub = FakeHub::start().serving(std::slice::from_ref(&served));
    let mut listener = HeaderListener::default();

    complete(
        Setup::of(&hub)
            .downloader
            .download(&served.file, &mut listener),
    );

    assert_eq!(listener.headers, [FileHeader::Damaged]);
}
