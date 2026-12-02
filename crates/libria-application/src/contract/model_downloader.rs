//! The contract of [`ModelDownloader`]: what any implementation must do,
//! wherever it downloads from and whatever disk it writes to. Each function
//! is one rule; it takes a downloader serving the files the rule needs,
//! made by the implementation's own builder, and fails loudly when the
//! rule is broken. Run them all with [`model_downloader_contract!`].
//!
//! The files are a few hundred kibibytes: enough for any implementation
//! to report its progress several times along the way, which the rules on
//! cancelling rely on.
//!
//! [`model_downloader_contract!`]: crate::model_downloader_contract

// This module is test code that ships in the library, behind the
// `test-support` feature, so that other crates can run it. Clippy only
// treats `#[test]` functions as tests; here too, failing loudly is the point.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::ops::ControlFlow;
use std::path::Path;

use libria_domain::{DownloadProgress, ModelFile, RemoteFile, RepositoryId, Sha256};

use crate::ports::{DownloadError, DownloadOutcome, DownloadedFile, ModelDownloader};

/// A file the catalogue serves to a downloader under contract, with its
/// content.
///
/// The fields are public because it is plain data: the rules build them
/// so that the file's size and SHA-256 are those of its content.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServedFile {
    /// The file, as the catalogue describes it.
    pub file: RemoteFile,
    /// The bytes the catalogue serves for it.
    pub content: Vec<u8>,
    /// When set, the first download of this file loses its connection
    /// once this many bytes are on disk; the downloads after it go
    /// through. It is a multiple of 16 KiB, so implementations that report
    /// their progress in steps of that size meet it exactly.
    pub connection_drops_at: Option<u64>,
}

/// Writes one `#[test]` per rule of the [`ModelDownloader`] contract, each
/// run on a downloader made by `$new_downloader`: a function or closure
/// that takes the [`ServedFile`]s and gives a downloader that fetches them
/// onto an empty disk. Invoke it in a test module of the crate that
/// implements the port:
///
/// ```ignore
/// mod contract {
///     libria_application::model_downloader_contract!(MyDownloader::serving);
/// }
/// ```
// The rules are listed by name and each one calls the function of the same
// name in this module: every new rule must be added to this list.
#[macro_export]
macro_rules! model_downloader_contract {
    ($new_downloader:expr) => {
        $crate::model_downloader_contract!(@rules $new_downloader;
            a_file_never_downloaded_has_no_partial_bytes,
            a_complete_download_gives_the_path_and_the_sha256_of_the_file,
            the_progress_is_reported_as_the_bytes_arrive_up_to_the_file_size,
            a_complete_file_is_not_a_partial_one,
            a_cancelled_download_keeps_the_bytes_reported_so_far,
            the_next_download_continues_after_the_partial_bytes,
            a_dropped_connection_fails_and_keeps_the_bytes_received,
            the_download_after_a_dropped_connection_completes_the_file,
            discarding_a_partial_file_deletes_its_bytes,
            discarding_a_file_never_downloaded_is_not_an_error,
            files_are_kept_apart,
            the_free_space_can_be_read,
        );
    };
    (@rules $new_downloader:expr; $($rule:ident),+ $(,)?) => {
        $(
            #[test]
            fn $rule() {
                $crate::contract::model_downloader::$rule(&($new_downloader));
            }
        )+
    };
}

/// The content of the first file: 256 KiB.
fn first_content() -> Vec<u8> {
    (0..256 * 1024).map(|i: u32| (i % 251) as u8).collect()
}

/// The SHA-256 of [`first_content`].
const FIRST_SHA256: &str = "31a1f9dea0169551092d05e8bf4a446228c8c3eb4c9b713c66adcb7fd53c89be";

/// The content of the second file: 192 KiB, other bytes.
fn second_content() -> Vec<u8> {
    (0..192 * 1024).map(|i: u32| (i * 7 % 253) as u8).collect()
}

/// The SHA-256 of [`second_content`].
const SECOND_SHA256: &str = "d90bd091ec548f787b4d39d2847c5a4706066bb0606b39fc0fab6c150730ff56";

fn served(repository: &str, name: &str, content: Vec<u8>, sha256: &str) -> ServedFile {
    let file = ModelFile::new(
        name,
        content.len() as u64,
        Sha256::from_hex(sha256).unwrap(),
    )
    .unwrap();
    ServedFile {
        file: RemoteFile {
            repository: RepositoryId::new(repository).unwrap(),
            file,
        },
        content,
        connection_drops_at: None,
    }
}

/// A model file at the root of its repository.
fn first_file() -> ServedFile {
    served(
        "Qwen/Qwen2.5-0.5B-Instruct-GGUF",
        "qwen2.5-0.5b-instruct-q4_k_m.gguf",
        first_content(),
        FIRST_SHA256,
    )
}

/// A model file in a folder of another repository.
fn second_file() -> ServedFile {
    served(
        "unsloth/Qwen3-8B-GGUF",
        "Q8_0/Qwen3-8B-Q8_0.gguf",
        second_content(),
        SECOND_SHA256,
    )
}

/// The size of the first file, in bytes.
fn first_size() -> u64 {
    first_file().file.file.size_bytes()
}

/// Downloads `file` to the end, and gives the result and every progress
/// reported.
fn download_all(
    downloader: &mut impl ModelDownloader,
    file: &RemoteFile,
) -> (
    Result<DownloadOutcome, DownloadError>,
    Vec<DownloadProgress>,
) {
    let mut reported = Vec::new();
    let result = downloader.download(file, &mut |progress| {
        reported.push(progress);
        ControlFlow::Continue(())
    });
    (result, reported)
}

/// Downloads `file` and cancels at the first progress reported, and gives
/// the bytes it reported then.
fn download_and_cancel(downloader: &mut impl ModelDownloader, file: &RemoteFile) -> u64 {
    let mut reported = None;
    let result = downloader.download(file, &mut |progress| {
        reported = Some(progress.downloaded_bytes());
        ControlFlow::Break(())
    });
    assert_eq!(result, Ok(DownloadOutcome::Cancelled));
    reported.expect("no progress was reported before the end")
}

fn complete(result: Result<DownloadOutcome, DownloadError>) -> DownloadedFile {
    match result {
        Ok(DownloadOutcome::Complete(downloaded)) => downloaded,
        other => panic!("expected a complete download, got {other:?}"),
    }
}

/// Nothing is on disk for a file no download has started.
pub fn a_file_never_downloaded_has_no_partial_bytes<D: ModelDownloader>(
    new_downloader: &impl Fn(Vec<ServedFile>) -> D,
) {
    let file = first_file();
    let downloader = new_downloader(vec![file.clone()]);

    assert_eq!(downloader.partial_size(&file.file), Ok(0));
}

/// A complete download gives the path it wrote, which ends with the file's
/// name in its repository, and the SHA-256 of the bytes written.
pub fn a_complete_download_gives_the_path_and_the_sha256_of_the_file<D: ModelDownloader>(
    new_downloader: &impl Fn(Vec<ServedFile>) -> D,
) {
    let file = second_file();
    let mut downloader = new_downloader(vec![file.clone()]);

    let (result, _) = download_all(&mut downloader, &file.file);

    let downloaded = complete(result);
    assert!(
        downloaded.path.ends_with(Path::new(file.file.file.name())),
        "{}",
        downloaded.path.display()
    );
    assert_eq!(&downloaded.sha256, file.file.file.sha256());
}

/// The progress is reported several times, never goes back, always counts
/// out of the file's size, and ends with every byte.
pub fn the_progress_is_reported_as_the_bytes_arrive_up_to_the_file_size<D: ModelDownloader>(
    new_downloader: &impl Fn(Vec<ServedFile>) -> D,
) {
    let file = first_file();
    let mut downloader = new_downloader(vec![file.clone()]);

    let (_, reported) = download_all(&mut downloader, &file.file);

    assert!(reported.len() > 1, "{} progress reported", reported.len());
    let downloaded: Vec<u64> = reported.iter().map(|p| p.downloaded_bytes()).collect();
    assert!(downloaded.is_sorted(), "{downloaded:?}");
    assert!(reported.iter().all(|p| p.total_bytes() == first_size()));
    assert_eq!(downloaded.last(), Some(&first_size()));
}

/// Once a file is complete, it is no longer a partial one.
pub fn a_complete_file_is_not_a_partial_one<D: ModelDownloader>(
    new_downloader: &impl Fn(Vec<ServedFile>) -> D,
) {
    let file = first_file();
    let mut downloader = new_downloader(vec![file.clone()]);

    let (result, _) = download_all(&mut downloader, &file.file);

    complete(result);
    assert_eq!(downloader.partial_size(&file.file), Ok(0));
}

/// A download stopped by its listener ends as cancelled, not failed, and
/// keeps on disk the bytes it had reported, as a partial file.
pub fn a_cancelled_download_keeps_the_bytes_reported_so_far<D: ModelDownloader>(
    new_downloader: &impl Fn(Vec<ServedFile>) -> D,
) {
    let file = first_file();
    let mut downloader = new_downloader(vec![file.clone()]);

    let reported = download_and_cancel(&mut downloader, &file.file);

    assert!(0 < reported && reported < first_size(), "{reported}");
    assert_eq!(downloader.partial_size(&file.file), Ok(reported));
}

/// The next download of a partly downloaded file starts after the bytes
/// kept, counts them in its progress, and gives the SHA-256 of the whole
/// file: the kept bytes and the new ones.
pub fn the_next_download_continues_after_the_partial_bytes<D: ModelDownloader>(
    new_downloader: &impl Fn(Vec<ServedFile>) -> D,
) {
    let file = first_file();
    let mut downloader = new_downloader(vec![file.clone()]);
    let kept = download_and_cancel(&mut downloader, &file.file);

    let (result, reported) = download_all(&mut downloader, &file.file);

    let first = reported.first().unwrap().downloaded_bytes();
    assert!(first > kept, "first progress {first}, {kept} bytes kept");
    assert_eq!(&complete(result).sha256, file.file.file.sha256());
}

/// A download whose connection drops fails with a network error, and
/// keeps on disk every byte received, as a partial file.
pub fn a_dropped_connection_fails_and_keeps_the_bytes_received<D: ModelDownloader>(
    new_downloader: &impl Fn(Vec<ServedFile>) -> D,
) {
    let mut file = first_file();
    file.connection_drops_at = Some(64 * 1024);
    let mut downloader = new_downloader(vec![file.clone()]);

    let (result, _) = download_all(&mut downloader, &file.file);

    assert!(
        matches!(result, Err(DownloadError::Network(_))),
        "{result:?}"
    );
    assert_eq!(downloader.partial_size(&file.file), Ok(64 * 1024));
}

/// After a dropped connection, the next download continues the file and
/// completes it, with the SHA-256 of the whole file.
pub fn the_download_after_a_dropped_connection_completes_the_file<D: ModelDownloader>(
    new_downloader: &impl Fn(Vec<ServedFile>) -> D,
) {
    let mut file = first_file();
    file.connection_drops_at = Some(64 * 1024);
    let mut downloader = new_downloader(vec![file.clone()]);
    let _ = download_all(&mut downloader, &file.file);

    let (result, reported) = download_all(&mut downloader, &file.file);

    assert!(reported.first().unwrap().downloaded_bytes() > 64 * 1024);
    assert_eq!(&complete(result).sha256, file.file.file.sha256());
}

/// Discarding a partly downloaded file deletes its bytes.
pub fn discarding_a_partial_file_deletes_its_bytes<D: ModelDownloader>(
    new_downloader: &impl Fn(Vec<ServedFile>) -> D,
) {
    let file = first_file();
    let mut downloader = new_downloader(vec![file.clone()]);
    download_and_cancel(&mut downloader, &file.file);

    downloader.discard(&file.file).unwrap();

    assert_eq!(downloader.partial_size(&file.file), Ok(0));
}

/// Discarding a file that has nothing on disk does nothing, and is not an
/// error.
pub fn discarding_a_file_never_downloaded_is_not_an_error<D: ModelDownloader>(
    new_downloader: &impl Fn(Vec<ServedFile>) -> D,
) {
    let file = first_file();
    let mut downloader = new_downloader(vec![file.clone()]);

    assert_eq!(downloader.discard(&file.file), Ok(()));
}

/// Each file has its own bytes on disk: a partial file is kept while
/// another file downloads, and each download gives its own file's SHA-256.
pub fn files_are_kept_apart<D: ModelDownloader>(new_downloader: &impl Fn(Vec<ServedFile>) -> D) {
    let first = first_file();
    let second = second_file();
    let mut downloader = new_downloader(vec![first.clone(), second.clone()]);
    let kept = download_and_cancel(&mut downloader, &first.file);

    assert_eq!(downloader.partial_size(&second.file), Ok(0));
    let (result, _) = download_all(&mut downloader, &second.file);

    assert_eq!(&complete(result).sha256, second.file.file.sha256());
    assert_eq!(downloader.partial_size(&first.file), Ok(kept));
}

/// The free space of the disk downloads are written to can be read.
pub fn the_free_space_can_be_read<D: ModelDownloader>(
    new_downloader: &impl Fn(Vec<ServedFile>) -> D,
) {
    let downloader = new_downloader(vec![first_file()]);

    let available = downloader.available_space().unwrap();

    assert!(available > 0);
}
