use std::ops::ControlFlow;

use libria_domain::{DownloadProgress, LocalModel, RemoteFile};

use crate::ApplicationError;
use crate::ports::{Clock, DownloadOutcome, ModelDownloader, ModelLibrary};

/// How a download the user asked for ended, when it did not fail.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DownloadModelOutcome {
    /// The file is complete and checked, and now in the library.
    Added(LocalModel),
    /// The user stopped the download.
    Cancelled,
}

/// Use case: the user downloads a model file from the catalogue, from a
/// repository published under `licence` (as the catalogue's search gave
/// it), and `on_progress` hears how far it has gone; returning `Break`
/// cancels it.
///
/// - It is refused with [`ApplicationError::NotEnoughDiskSpace`], before
///   anything is downloaded, when the disk cannot hold the bytes still
///   missing (a partial file left by an earlier download counts).
/// - Cancelled, it deletes what was downloaded.
/// - Cut by a failure, it keeps what was downloaded, which the next
///   download of the file continues.
/// - Complete, its SHA-256 is compared with the catalogue's: when they
///   differ the file is deleted ([`ApplicationError::ChecksumMismatch`]).
///
/// The file enters the library only once complete and checked, with its
/// licence, added at the time the download ended.
pub fn download_model(
    downloader: &mut dyn ModelDownloader,
    library: &mut dyn ModelLibrary,
    clock: &dyn Clock,
    file: &RemoteFile,
    licence: Option<&str>,
    on_progress: &mut dyn FnMut(DownloadProgress) -> ControlFlow<()>,
) -> Result<DownloadModelOutcome, ApplicationError> {
    check_disk_space(downloader, file)?;
    match downloader.download(file, on_progress)? {
        DownloadOutcome::Cancelled => {
            downloader.discard(file)?;
            Ok(DownloadModelOutcome::Cancelled)
        }
        DownloadOutcome::Complete(downloaded) => {
            if downloaded.sha256 != *file.file.sha256() {
                downloader.discard(file)?;
                return Err(ApplicationError::ChecksumMismatch);
            }
            let model = LocalModel::downloaded(
                downloaded.path,
                file.clone(),
                licence.map(str::to_owned),
                clock.now(),
            )?;
            library.add(&model)?;
            Ok(DownloadModelOutcome::Added(model))
        }
    }
}

/// Refuses a download when the disk cannot hold the bytes of `file` still
/// missing.
fn check_disk_space(
    downloader: &dyn ModelDownloader,
    file: &RemoteFile,
) -> Result<(), ApplicationError> {
    let already_on_disk = downloader.partial_size(file)?;
    let needed_bytes = file.file.size_bytes().saturating_sub(already_on_disk);
    let available_bytes = downloader.available_space()?;
    if available_bytes < needed_bytes {
        return Err(ApplicationError::NotEnoughDiskSpace {
            needed_bytes,
            available_bytes,
        });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use libria_domain::{ModelFile, ModelOrigin, RepositoryId, Sha256, Timestamp};

    use super::*;
    use crate::fakes::{FakeClock, FakeModelDownloader, FakeModelLibrary};
    use crate::ports::DownloadError;

    /// The licence of the repository the file comes from.
    const LICENCE: Option<&str> = Some("apache-2.0");

    /// When the downloads below end.
    fn clock() -> FakeClock {
        FakeClock::at(Timestamp::from_unix_millis(5_000))
    }

    /// A 4,000-byte file, which the downloaders below fetch 1,000 bytes at
    /// a time.
    fn remote_file() -> RemoteFile {
        RemoteFile {
            repository: RepositoryId::new("Qwen/Qwen2.5-0.5B-Instruct-GGUF").unwrap(),
            file: ModelFile::new(
                "qwen2.5-0.5b-instruct-q4_k_m.gguf",
                4_000,
                Sha256::from_hex(&"ab".repeat(32)).unwrap(),
            )
            .unwrap(),
        }
    }

    fn downloader() -> FakeModelDownloader {
        FakeModelDownloader::default().in_steps_of(1_000)
    }

    /// Runs the use case and gives its result and the downloaded byte
    /// counts it reported.
    fn download(
        downloader: &mut FakeModelDownloader,
        library: &mut FakeModelLibrary,
    ) -> (Result<DownloadModelOutcome, ApplicationError>, Vec<u64>) {
        let mut reported = Vec::new();
        let result = download_model(
            downloader,
            library,
            &clock(),
            &remote_file(),
            LICENCE,
            &mut |progress| {
                reported.push(progress.downloaded_bytes());
                ControlFlow::Continue(())
            },
        );
        (result, reported)
    }

    fn library_paths(library: &FakeModelLibrary) -> Vec<std::path::PathBuf> {
        library
            .list()
            .unwrap()
            .iter()
            .map(|model| model.path().to_owned())
            .collect()
    }

    #[test]
    fn a_complete_file_with_the_right_checksum_is_added_to_the_library() {
        let mut downloader = downloader();
        let mut library = FakeModelLibrary::default();

        let (result, _) = download(&mut downloader, &mut library);

        let expected = LocalModel::downloaded(
            FakeModelDownloader::path_of(&remote_file()),
            remote_file(),
            LICENCE.map(str::to_owned),
            Timestamp::from_unix_millis(5_000),
        )
        .unwrap();
        assert_eq!(result, Ok(DownloadModelOutcome::Added(expected.clone())));
        assert_eq!(library.list(), Ok(vec![expected.clone()]));
        assert_eq!(
            expected.origin(),
            &ModelOrigin::Downloaded {
                file: remote_file(),
                licence: Some("apache-2.0".to_owned()),
            }
        );
    }

    #[test]
    fn the_progress_is_reported_as_the_bytes_arrive() {
        let (_, reported) = download(&mut downloader(), &mut FakeModelLibrary::default());

        assert_eq!(reported, [1_000, 2_000, 3_000, 4_000]);
    }

    #[test]
    fn a_disk_without_room_for_the_file_is_refused_before_downloading() {
        let mut downloader = downloader().with_available_space(3_999);
        let mut library = FakeModelLibrary::default();

        let (result, _) = download(&mut downloader, &mut library);

        assert_eq!(
            result,
            Err(ApplicationError::NotEnoughDiskSpace {
                needed_bytes: 4_000,
                available_bytes: 3_999,
            })
        );
        assert_eq!(downloader.download_calls(), []);
        assert!(library_paths(&library).is_empty());
    }

    #[test]
    fn a_disk_with_exactly_room_for_the_file_is_enough() {
        let mut downloader = downloader().with_available_space(4_000);

        let (result, _) = download(&mut downloader, &mut FakeModelLibrary::default());

        assert!(matches!(result, Ok(DownloadModelOutcome::Added(_))));
    }

    #[test]
    fn a_resumed_download_only_needs_room_for_the_bytes_still_missing() {
        let mut downloader = downloader()
            .with_partial_file(&remote_file(), 3_000)
            .with_available_space(1_000);

        let (result, _) = download(&mut downloader, &mut FakeModelLibrary::default());

        assert!(matches!(result, Ok(DownloadModelOutcome::Added(_))));
    }

    #[test]
    fn a_file_whose_checksum_does_not_match_is_deleted_and_not_added() {
        let other = Sha256::from_hex(&"cd".repeat(32)).unwrap();
        let mut downloader = downloader().serving_content_with(&remote_file(), other);
        let mut library = FakeModelLibrary::default();

        let (result, _) = download(&mut downloader, &mut library);

        assert_eq!(result, Err(ApplicationError::ChecksumMismatch));
        assert_eq!(downloader.bytes_on_disk(&remote_file()), 0);
        assert!(library_paths(&library).is_empty());
    }

    #[test]
    fn a_cancelled_download_deletes_its_partial_file_and_adds_nothing() {
        let mut downloader = downloader();
        let mut library = FakeModelLibrary::default();
        let mut steps = 0;

        let result = download_model(
            &mut downloader,
            &mut library,
            &clock(),
            &remote_file(),
            LICENCE,
            &mut |_| {
                steps += 1;
                if steps == 2 {
                    ControlFlow::Break(())
                } else {
                    ControlFlow::Continue(())
                }
            },
        );

        assert_eq!(result, Ok(DownloadModelOutcome::Cancelled));
        assert!(library_paths(&library).is_empty());
        assert_eq!(downloader.bytes_on_disk(&remote_file()), 0);
    }

    #[test]
    fn a_download_cut_by_the_network_keeps_its_partial_file_and_adds_nothing() {
        let failure = DownloadError::Network("connection reset".to_owned());
        let mut downloader = downloader().dropping_connection_at(2_000, failure.clone());
        let mut library = FakeModelLibrary::default();

        let (result, _) = download(&mut downloader, &mut library);

        assert_eq!(result, Err(ApplicationError::Download(failure)));
        assert!(library_paths(&library).is_empty());
        assert_eq!(downloader.bytes_on_disk(&remote_file()), 2_000);
    }

    #[test]
    fn the_next_download_resumes_from_the_partial_file() {
        let failure = DownloadError::Network("connection reset".to_owned());
        let mut downloader = downloader().dropping_connection_at(2_000, failure);
        let mut library = FakeModelLibrary::default();
        let _ = download(&mut downloader, &mut library);

        let (result, reported) = download(&mut downloader, &mut library);

        assert!(matches!(result, Ok(DownloadModelOutcome::Added(_))));
        assert_eq!(downloader.download_calls()[1].from_byte, 2_000);
        assert_eq!(reported, [3_000, 4_000]);
        assert_eq!(downloader.bytes_on_disk(&remote_file()), 4_000);
    }
}
